//! The window: top bar with the mode switcher, then (in Code mode) the company rail, the
//! sidebar of projects and their foxes, the fox header and session tabs with their terminal,
//! the right panel, and the footer.
//!
//! Each row is You (the project's `repo/`) or a fox's own folder on the project (see `data`).
//! They are reloaded off the UI thread every few seconds, when the window comes to the front,
//! when a tab's process exits and after a fox gets a folder. Tab sets are keyed by folder, so
//! they survive reloads. In code, a row is still called a worktree: that is what git calls it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

mod activity;
mod agent_cards;
mod agent_install;
mod channels;
mod commands_menu;
mod companies;
mod companies_pages;
mod company_home;
mod home_work;
mod foxes;
mod hire_page;
mod illustrations;
pub(crate) mod lights;
mod live;
mod menu;
mod menu_bar;
mod new_company;
mod new_worktree;
mod onboarding;
mod org_chart;
mod pane_view;
mod plans;
mod portraits;
mod project_tile;
mod projects;
mod settings_page;
mod setup_guide;
mod skills_sheet;
mod storage;
pub(crate) use storage::live_session_files;
mod task_page;
mod tasks;
mod update_card;
mod worker_settings;
mod workers;

use foxes::NewFoxForm;
use menu::{AgentSettings, Agents, Menu};

use gpui::{
    AnyElement, App, Context, Div, FontWeight, Hsla, SharedString, Stateful, Subscription, Window, div, prelude::*, px,
};
use loomfox_agents::SessionStatus;
use loomfox_agents::session::SessionFile;
use loomfox_core::WorktreeKind;
use loomfox_core::git::GitStatus;

use crate::brand;
use crate::browser::BrowserView;
use crate::data::{self, CompanyView, ProjectView, WorktreeRow};
use crate::fonts;
use crate::icons::{
    CHECK, CHEVRON_DOWN, CIRCLE_CHECK, FILE_CODE, FILE_TEXT, FOLDER, GIT_BRANCH, GLOBE, PLUS, SMARTPHONE,
    SQUARE_TERMINAL, USERS, icon,
};
use crate::markdown::MarkdownView;
use crate::simulator::SimulatorView;
use crate::tabs::{Mark, OpenTab, Tab};
use crate::terminal_view::{Exited, Launch, Record, TerminalView};
use crate::theme::{ActiveTheme, Theme};
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::kbd::Kbd;
use crate::ui::scroll_area::ScrollArea;
use crate::ui::separator::Separator;
use crate::ui::tabs::Tabs;
use crate::ui::tooltip::Tooltip;
use crate::viewer::FileViewer;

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
        gpui::KeyBinding::new("cmd-s", crate::markdown::Save, Some("Markdown")),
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
const COMPANIES_MODE: usize = 0;
const CODE_MODE: usize = 1;
const MARKET_MODE: usize = 2;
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

/// A worktree's session tabs, in panes. Every worktree keeps its own, and switching worktrees
/// only switches which set shows: the processes keep running.
type TabSet = crate::panes::Layout<OpenTab>;
/// One pane's tabs.
type TabPane = crate::panes::Pane<OpenTab>;

pub struct Shell {
    root: Option<PathBuf>,
    companies: Vec<CompanyView>,
    git: HashMap<PathBuf, GitStatus>,
    mono: SharedString,
    mode: usize,
    company: usize,
    /// Companies mode: its page and what its dialogs hold.
    co: companies::CompaniesUi,
    /// Home's Give someone a task.
    home: company_home::HomeComposer,
    /// The task page: which task, its tab, and its reply box.
    tp: task_page::TaskPageUi,
    /// The channel shown, its thread, composer and New channel.
    ch: channels::ChannelUi,
    /// Settings › a worker, Connectors, Skills library and You.
    ws: worker_settings::WorkerSettingsUi,
    /// Settings › Hire a worker, beyond the shared `new_fox` form.
    hire: hire_page::HireUi,
    /// The menu bar's state and dialogs.
    bar: menu_bar::MenuBarUi,
    /// New company, while it is open: a full page in place of the mode.
    new_co: Option<new_company::NewCo>,
    /// The new company's CEO drafting its first hires and tasks.
    kickoff: Option<new_company::KickoffRun>,
    /// Settings › Storage: the last scan and measure.
    storage: storage::StorageUi,
    /// Each AI agent's plan usage: the status bar's Plans and its popover.
    plans: plans::PlansUi,
    /// The selected worktree's folder.
    selected: Option<PathBuf>,
    right_tab: usize,
    /// The Files panel.
    files: gpui::Entity<crate::files_panel::FilesPanel>,
    tab_sets: HashMap<PathBuf, TabSet>,
    menu: Menu,
    agents: Agents,
    agent_settings: AgentSettings,
    new_fox: NewFoxForm,
    profile: portraits::ProfileForm,
    skills_sheet: skills_sheet::SkillsSheet,
    updates: update_card::UpdateState,
    tasks: tasks::TaskUi,
    projects: projects::ProjectsUi,
    workers: workers::WorkersUi,
    activity: activity::ActivityUi,
    panes: pane_view::PanesUi,
    commands: commands_menu::CommandsUi,
    onboarding: onboarding::OnboardingUi,
    /// Installing agents: the confirm sheet and each install's terminal.
    install: agent_install::InstallUi,
    /// Changed files' status letters in rows with a file tab open, by full path.
    file_status: HashMap<PathBuf, char>,
    /// Startup is putting tabs back (in their saved panes).
    restoring_now: bool,
    refreshing: bool,
    /// Stale references were looked for once, on the first load.
    pruned_once: bool,
    /// Host sessions this app has shown (or closed): only others are picked up.
    seen_sessions: std::collections::HashSet<u64>,
    /// Watches the Loomfox folder for changes made outside the app (the CLI, an agent).
    _watcher: Option<notify::RecommendedWatcher>,
    _subscriptions: Vec<Subscription>,
    /// Saves the window's place once it has stopped moving or resizing for a moment.
    window_save: Option<gpui::Task<()>>,
    /// Focus when nothing inside has it (Companies or Market mode, where no tab is drawn), so
    /// the menu bar's items still find their handlers.
    root_focus: gpui::FocusHandle,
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
        let files = cx.new(crate::files_panel::FilesPanel::new);
        let file_events = cx.subscribe_in(&files, window, |this: &mut Self, _, event, window, cx| match event {
            crate::files_panel::FilesEvent::Open(path, line, focus_tab) => {
                this.open_file(path.clone(), window, cx);
                if !focus_tab {
                    let handle = gpui::Focusable::focus_handle(&this.files, cx);
                    window.focus(&handle, cx);
                }
                if let Some(line) = *line
                    && let Some(Tab::Viewer(view)) = this.active_tab().map(|tab| &tab.tab)
                {
                    view.update(cx, |view, cx| view.go_to_line(line, cx));
                }
            },
        });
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
            co: Default::default(),
            home: company_home::HomeComposer::new(cx),
            tp: task_page::TaskPageUi::new(cx),
            ch: channels::ChannelUi::new(cx),
            ws: worker_settings::WorkerSettingsUi::new(cx),
            hire: hire_page::HireUi::new(cx),
            bar: Default::default(),
            new_co: None,
            kickoff: None,
            storage: Default::default(),
            plans: Default::default(),
            selected: None,
            right_tab: 0,
            files,
            tab_sets: HashMap::new(),
            menu: Menu {
                open: false,
                search,
                highlight: 0,
                submenu: None,
                run_as: None,
                files: Vec::new(),
                trigger: Default::default(),
                commands: Vec::new(),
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
            new_fox: NewFoxForm::new(cx),
            updates: update_card::UpdateState::new(),
            profile: portraits::ProfileForm::new(cx),
            skills_sheet: skills_sheet::SkillsSheet::new(cx),
            tasks: tasks::TaskUi::new(cx),
            projects: projects::ProjectsUi::new(cx),
            workers: workers::WorkersUi::default(),
            activity: activity::ActivityUi::new(),
            panes: pane_view::PanesUi::new(cx),
            commands: commands_menu::CommandsUi::new(cx),
            onboarding: onboarding::OnboardingUi::new(cx),
            install: agent_install::InstallUi::default(),
            file_status: HashMap::new(),
            restoring_now: false,
            refreshing: false,
            pruned_once: false,
            seen_sessions: Default::default(),
            _watcher: None,
            _subscriptions: vec![activation, search_events, file_events],
            window_save: None,
            root_focus: cx.focus_handle(),
        };
        // Screenshot builds keep a fixed window, so their shots stay comparable.
        if !cfg!(feature = "screenshot") {
            let place = cx.observe_window_bounds(window, |this, window, cx| {
                let saved = crate::window_state::SavedWindow::from_bounds(window.window_bounds());
                this.window_save = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                    let _ = this.update(cx, |this, _| this.remember_window(saved));
                }));
            });
            shell._subscriptions.push(place);
        }
        // Quitting hangs up on every tab's process: record it in their session files.
        let quit = cx.on_app_quit(|this, cx| {
            let views: Vec<_> =
                this.tab_sets.values().flat_map(|set| set.tabs()).filter_map(|tab| tab.terminal().cloned()).collect();
            for view in views {
                view.update(cx, |view, _| view.record_hangup());
            }
            async {}
        });
        shell._subscriptions.push(quit);
        // A group's inline name: Return keeps it, and so does a click away.
        let group_named = cx.subscribe(&shell.projects.group_name, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Submit(_) = event {
                this.finish_group_edit(true, cx);
            }
        });
        shell._subscriptions.push(group_named);
        // Settings › a project: Return saves its name, its letters, or its colour.
        for (input, save) in [
            (shell.projects.settings_name.clone(), Shell::save_settings_name as fn(&mut Shell, &mut Context<Shell>)),
            (shell.projects.settings_letters.clone(), Shell::save_settings_letters),
            (shell.projects.settings_hex.clone(), Shell::save_settings_hex),
        ] {
            let saved = cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
                if let InputEvent::Submit(_) = event {
                    save(this, cx);
                }
            });
            shell._subscriptions.push(saved);
        }
        let searched = cx.subscribe(&shell.projects.settings_search, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change(_) = event {
                cx.notify();
            }
        });
        shell._subscriptions.push(searched);
        let group_handle = gpui::Focusable::focus_handle(shell.projects.group_name.read(cx), cx);
        let group_blur = cx.on_blur(&group_handle, window, |this, _, cx| this.finish_group_edit(true, cx));
        shell._subscriptions.push(group_blur);
        // Settings › a worker: Return saves a field; Instructions saves when it loses focus.
        for (input, field) in [
            (shell.ws.name.clone(), "name"),
            (shell.ws.role.clone(), "role"),
            (shell.ws.monthly.clone(), "monthly"),
            (shell.ws.per_task.clone(), "per_task"),
        ] {
            let saved = cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
                if let InputEvent::Submit(_) = event {
                    this.ws_save_field(field, cx);
                }
            });
            shell._subscriptions.push(saved);
            let handle = gpui::Focusable::focus_handle(input.read(cx), cx);
            let blurred = cx.on_blur(&handle, window, move |this, _, cx| this.ws_save_field(field, cx));
            shell._subscriptions.push(blurred);
        }
        let instructions = gpui::Focusable::focus_handle(shell.ws.instructions.read(cx), cx);
        let instructions_blur = cx.on_blur(&instructions, window, |this, _, cx| this.ws_save_field("instructions", cx));
        shell._subscriptions.push(instructions_blur);
        let mcp = cx.subscribe(&shell.ws.mcp_target, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Submit(_) = event {
                this.ws_add_mcp(cx);
            }
        });
        shell._subscriptions.push(mcp);
        // The Library list narrows as its search is typed in.
        let filter = cx.subscribe(&shell.skills_sheet.filter, |_, _, _: &InputEvent, cx| cx.notify());
        shell._subscriptions.push(filter);
        // The setup flow's worker preview follows the name and role as they are typed.
        for input in [shell.new_fox.name.clone(), shell.new_fox.role.clone()] {
            let typed = cx.subscribe(&input, |this, _, _: &InputEvent, cx| {
                if this.onboarding.open {
                    cx.notify();
                }
            });
            shell._subscriptions.push(typed);
        }
        // Return in the first step's name field goes on, as Continue does.
        let submit = cx.subscribe_in(&shell.onboarding.company_name, window, |this, _, event: &InputEvent, window, cx| {
            match event {
                InputEvent::Submit(_) if this.onboarding.open => this.setup_continue(window, cx),
                // The initials follow the name as it is typed.
                InputEvent::Change(_) => cx.notify(),
                _ => {},
            }
        });
        shell._subscriptions.push(submit);
        // The first step's name: the company's default name follows it; Return goes on.
        let named = cx.subscribe_in(&shell.onboarding.user_name, window, |this, _, event: &InputEvent, window, cx| {
            match event {
                InputEvent::Submit(_) if this.onboarding.open => this.setup_continue(window, cx),
                InputEvent::Change(_) => this.follow_user_name(cx),
                _ => {},
            }
        });
        shell._subscriptions.push(named);
        // A clone is named for its URL: the line under it follows.
        let url = cx.subscribe(&shell.tasks.new_project.url, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change(_)) {
                this.follow_project_source(cx);
            }
        });
        shell._subscriptions.push(url);
        if std::env::var_os("LOOMFOX_LOG_UPDATE").is_some() {
            eprintln!("loomfox: started pid {} build {}", std::process::id(), crate::update::BUILD_ID);
        }
        shell.watch_for_updates(cx);
        // References left from an earlier run to a project folder that is gone now.
        shell.forget_missing_projects(&[]);
        shell.restoring_now = true;
        shell.restore_tabs(cx);
        shell.restoring_now = false;
        shell.finish_restore();
        shell.follow_changes(cx);
        shell.poll_sessions(cx);
        shell.start_storage(cx);
        if !shell.companies.is_empty() {
            // Code mode opens on the first company with code to show.
            let first =
                shell.companies.iter().position(|company| company.code_projects().next().is_some()).unwrap_or(0);
            shell.select_company(first, window, cx);
        }
        // The path picked at setup decides the mode Loomfox opens in; none keeps Code.
        if let Some(path) = shell.saved_path() {
            shell.mode = path.mode();
        }
        crate::ui::motion::prime();
        onboarding::prime_default_company_name();
        shell.check_setup(cx);
        shell
    }

    /// Reads the worktrees and their git status again, off the UI thread.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        // Plan usage is asked at most every 5 minutes (refresh_plans keeps to that).
        self.refresh_plans(false, cx);
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        let root = self.root.clone();
        // File tabs show their file's git status.
        let with_files: Vec<PathBuf> = self
            .tab_sets
            .iter()
            .filter(|(_, set)| set.tabs().any(|tab| matches!(tab.tab, Tab::Viewer(_) | Tab::Markdown(_))))
            .map(|(path, _)| path.clone())
            .collect();
        let task = cx.background_executor().spawn(async move {
            data::scan_usage(root.clone());
            let companies = data::load(root);
            let git = data::statuses(&companies);
            let files: HashMap<PathBuf, char> = with_files
                .iter()
                .flat_map(|dir| {
                    let statuses = loomfox_core::git::file_statuses(dir).unwrap_or_default();
                    statuses.into_iter().map(move |(letter, path)| (dir.join(path), letter))
                })
                .collect();
            (companies, git, files)
        });
        cx.spawn(async move |this, cx| {
            let (companies, git, files) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.refreshing = false;
                this.file_status = files;
                this.apply(companies, git, cx);
            });
        })
        .detach();
    }

    /// Takes newly read companies, keeping the selected company and worktree where they still exist.
    fn apply(&mut self, companies: Vec<CompanyView>, git: HashMap<PathBuf, GitStatus>, cx: &mut Context<Self>) {
        let company_path = self.current_company().map(|company| company.path.clone());
        let before = std::mem::replace(&mut self.companies, companies);
        self.git = git;
        self.company = company_path
            .and_then(|path| self.companies.iter().position(|company| company.path == path))
            .unwrap_or(0)
            .min(self.companies.len().saturating_sub(1));
        self.sync_agents(cx);
        self.note_reviews(&before);
        self.forget_missing_projects(&before);
        let still_there = self.selected.as_ref().is_some_and(|path| self.rows().iter().any(|row| &row.path == path));
        if !still_there {
            self.selected = self.rows().first().map(|row| row.path.clone());
            self.ensure_tabs(cx);
        }
        self.enforce_budgets(cx);
        // A worker's answer lands in messages.jsonl from its own process.
        self.load_channel(cx);
        cx.notify();
    }

    /// When a project folder went away (removed, trashed, moved by hand): forgets what points at
    /// it (layouts, quick-command approvals, trusted repositories, Activity), quietly. Nothing
    /// is made again; its sessions in the host are not shown as tabs.
    fn forget_missing_projects(&mut self, before: &[CompanyView]) {
        let paths = |companies: &[CompanyView]| -> std::collections::BTreeSet<PathBuf> {
            companies.iter().flat_map(|company| company.projects.iter().map(|project| project.path.clone())).collect()
        };
        let (old, now) = (paths(before), paths(&self.companies));
        // On the first load, too: references left from a run before the folder went away.
        let first = !std::mem::replace(&mut self.pruned_once, true);
        if !first && old.iter().all(|path| now.contains(path)) {
            return;
        }
        if self.projects.state.prune_missing() {
            self.projects.state.save();
        }
        loomfox_core::git::prune_trusted();
        if self.activity.log.prune_missing_projects() {
            self.activity.log.save();
        }
        // Tab sets of rows that are gone and whose folder is gone too.
        let rows: std::collections::BTreeSet<PathBuf> = self.rows().iter().map(|row| row.path.clone()).collect();
        self.tab_sets.retain(|path, _| rows.contains(path) || path.exists());
    }

    fn select_company(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.company = ix;
        self.sync_agents(cx);
        let first = self.rows().first().map(|row| row.path.clone());
        self.select_worktree(first, window, cx);
    }

    fn select_worktree(&mut self, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = path;
        self.ensure_tabs(cx);
        self.note_recent();
        self.focus_active(window, cx);
        cx.notify();
    }

    /// A worktree gets a shell tab the first time it is shown.
    fn ensure_tabs(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.selected.clone()
            && !self.tab_sets.contains_key(&path)
        {
            let Some(row) = self.rows().iter().find(|row| row.path == path) else { return };
            // A task not started (or done) has no folder to run in yet.
            if row.task.is_some() && !row.exists {
                return;
            }
            let fox = row.fox.clone();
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
        // The budget hard stop, checked at the launch itself whatever `paused_reason` says.
        let company = self.current_company().map(|company| company.path.clone());
        if let (Launch::Agent(_), Some(fox), Some(company)) = (&launch, &fox, &company)
            && let Some(refusal) = loomfox_core::usage::launch_refusal(company, fox)
        {
            eprintln!("loomfox: {refusal}");
            self.co.launch_refused = Some(refusal);
            cx.notify();
            return;
        }
        if matches!(launch, Launch::Agent(_)) {
            self.co.launch_refused = None;
        }
        let Some(company) = self.current_company() else {
            return;
        };
        let Some(project) = self.project_of(&row) else {
            return;
        };
        let (cwd, _) = self.cwd(&row);
        let mut env = HashMap::new();
        env.insert("LOOMFOX_COMPANY".to_string(), company.name.clone());
        env.insert("LOOMFOX_PROJECT".to_string(), project.id.clone());
        if let Some(fox) = &fox {
            env.insert("LOOMFOX_FOX".to_string(), fox.clone());
        }
        let tab_fox = fox.clone();
        let task_key = row.task.as_ref().map(|task| task.key.clone());
        if let Some(key) = &task_key {
            env.insert("LOOMFOX_TASK".to_string(), key.clone());
        }
        let record = match SessionFile::new(&project.path.join("sessions")) {
            Ok(file) => Some(Record {
                file,
                fox,
                company: Some(company.name.clone()),
                project: Some(project.id.clone()),
                task: task_key.clone(),
            }),
            Err(error) => {
                eprintln!("loomfox: no session record for {}: {error}", project.path.display());
                None
            },
        };
        // Every agent tab is a dispatch, as with `loomfox task start --agent`: a number other
        // sessions can mail, and (with a worker) a private copy of its memory. Its mail then
        // comes from a known sender rather than an unregistered agent.
        if let (Launch::Agent(spec), Some(record)) = (&launch, &record) {
            let core_project = loomfox_core::Project::open(&project.path);
            let started = loomfox_core::dispatch::start(
                &company.path,
                loomfox_core::dispatch::NewRun {
                    project: &core_project,
                    task: row.task.as_ref().map(|task| task.id.clone().unwrap_or_else(|| task.key.clone())),
                    worker: tab_fox.clone(),
                    by: Some(loomfox_core::fox::GOD.to_string()),
                    goal: row.task.as_ref().and_then(|task| task.goal),
                    channel: None,
                    agent: spec.id.clone(),
                    session_id: record.file.id.clone(),
                    session_file: record.file.path.clone(),
                },
            );
            match started {
                Ok(run) => {
                    env.insert("LOOMFOX_DISPATCH".to_string(), run.n.to_string());
                    if let Some(memory) = &run.memory {
                        env.insert("LOOMFOX_MEMORY".to_string(), memory.to_string_lossy().into_owned());
                    }
                },
                Err(error) => eprintln!("loomfox: the tab wasn't recorded as a dispatch: {error}"),
            }
        }
        // The worker's model, instructions and connectors, ahead of the agent's own arguments.
        let mut launch = launch;
        if let (Launch::Agent(spec), Some(fox)) = (&mut launch, &tab_fox) {
            match loomfox_core::worker::session_args(&company.path, fox, &spec.id, &project.path.join("sessions")) {
                Ok(extra) => {
                    spec.args.splice(0..0, extra);
                },
                Err(error) => eprintln!("loomfox: {fox}'s settings weren't applied: {error}"),
            }
        }
        let mono = self.mono.clone();
        // How a later app (after a quit or an update) puts the tab back: see `restore_tabs`.
        let meta = serde_json::json!({ "worktree": path.to_string_lossy(), "fox": tab_fox, "task": task_key });
        let view = cx.new(|cx| TerminalView::new(launch, cwd, env, record, meta, mono, cx));
        self.add_terminal_tab(path, view, tab_fox, cx);
    }

    fn add_terminal_tab(
        &mut self,
        path: &Path,
        view: gpui::Entity<TerminalView>,
        fox: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // Titles and statuses change the tab bar and the sidebar.
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&view, |this, _, _: &Exited, cx| this.refresh(cx)).detach();
        if let Some(id) = view.read(cx).host_id() {
            self.seen_sessions.insert(id);
        }
        self.push_tab(path, OpenTab { tab: Tab::Terminal(view), fox, name: None }, cx);
    }

    /// Shows again the tabs whose programs the session host kept running (or that ended while
    /// no app was open), each in its worktree and as its fox.
    fn restore_tabs(&mut self, cx: &mut Context<Self>) {
        let Some(host) = crate::host::shared() else { return };
        let sessions = match host.list() {
            Ok(sessions) => sessions,
            Err(error) => {
                eprintln!("loomfox: no sessions from the session host: {error}");
                return;
            },
        };
        let log = std::env::var_os("LOOMFOX_LOG_UPDATE").is_some();
        if log {
            eprintln!("loomfox: session host pid {} has {} sessions", host.host_pid, sessions.len());
        }
        self.pick_up(sessions, log, cx);
    }

    /// Shows the host's sessions this app hasn't shown yet, each as a tab in its row: those
    /// from before it started, and those started since by the CLI.
    fn pick_up(&mut self, sessions: Vec<crate::host::Info>, log: bool, cx: &mut Context<Self>) {
        let Some(host) = crate::host::shared() else { return };
        let mut restored = Vec::new();
        for info in sessions {
            if !self.seen_sessions.insert(info.id) {
                continue;
            }
            let Some(path) = info.meta["worktree"].as_str().map(PathBuf::from) else { continue };
            // A session whose folder is gone (its project was removed or trashed): not a tab.
            if !path.is_dir() {
                continue;
            }
            let fox = info.meta["fox"].as_str().map(str::to_string);
            let launch = match info.meta["launch"].as_str() {
                None | Some("shell") => Launch::Shell,
                Some(id) => Launch::Agent(
                    loomfox_agents::catalog::builtins().into_iter().find(|spec| spec.id == id).unwrap_or_else(|| {
                        // A custom agent: what the tab shows needs only its id and name.
                        let name = info.meta["name"].as_str().unwrap_or(id);
                        loomfox_agents::catalog::AgentSpec {
                            id: id.into(),
                            name: name.into(),
                            command: String::new(),
                            args: Vec::new(),
                            env: Vec::new(),
                            hooks: loomfox_agents::catalog::Hooks::None,
                            builtin: false,
                            enabled: true,
                            install: None,
                        }
                    }),
                ),
            };
            let mono = self.mono.clone();
            let view = cx.new(|cx| TerminalView::restore(&host, &info, launch, mono, cx));
            restored.push(view.clone());
            self.add_terminal_tab(&path, view, fox, cx);
        }
        if log && !restored.is_empty() {
            // What each restored tab shows once its output has been replayed.
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                for view in restored {
                    let Some((pid, text)) = view.read_with(cx, |view, _| view.describe()) else { continue };
                    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect();
                    eprintln!(
                        "loomfox: restored pid {pid}: {} lines, first {:?}, last {:?}",
                        lines.len(),
                        lines.first().unwrap_or(&""),
                        lines.last().unwrap_or(&"")
                    );
                }
            })
            .detach();
        }
    }

    /// Opens a tab that isn't a terminal in the selected row, as its fox.
    pub(crate) fn open_view_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else { return };
        // Titles (a page's, an unsaved file's) show in the tab bar.
        match &tab {
            Tab::Terminal(view) => cx.observe(view, |_, _, cx| cx.notify()).detach(),
            Tab::Markdown(view) => {
                cx.observe(view, |_, _, cx| cx.notify()).detach();
                cx.subscribe_in(view, window, |this, _, event: &crate::markdown::OpenFile, window, cx| {
                    this.open_file(event.0.clone(), window, cx)
                })
                .detach();
            },
            Tab::Viewer(view) => cx.observe(view, |_, _, cx| cx.notify()).detach(),
            Tab::Simulator(view) => cx.observe(view, |_, _, cx| cx.notify()).detach(),
            Tab::Browser(view) => cx.observe(view, |_, _, cx| cx.notify()).detach(),
            Tab::Diff(_) => {},
        }
        let fox = self.selected_row().and_then(|row| row.fox.clone());
        self.push_tab(&path, OpenTab { tab, fox, name: None }, cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    /// The folder new files go in: the selected fox's folder, or the project's repo for You.
    fn new_file_dir(&self) -> Option<PathBuf> {
        let row = self.selected_row()?;
        let (cwd, note) = self.cwd(row);
        note.is_none().then_some(cwd)
    }

    pub(crate) fn open_new_tab_kind(&mut self, kind: NewTabKind, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(cx);
        let mono = self.mono.clone();
        let root = self.current_company().map(|company| company.path.clone());
        let tab = match kind {
            NewTabKind::Browser => Tab::Browser(cx.new(|cx| BrowserView::new(None, window, cx))),
            NewTabKind::Markdown => {
                let Some(dir) = self.new_file_dir() else { return };
                let path = crate::markdown::untitled_path(&dir);
                // create_new: never truncate a file that appeared since the name was picked.
                if let Err(error) = std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                    eprintln!("loomfox: couldn't create {}: {error}", path.display());
                }
                Tab::Markdown(cx.new(|cx| MarkdownView::new(path, root, mono, window, cx)))
            },
            NewTabKind::Mobile => Tab::Simulator(cx.new(SimulatorView::new)),
        };
        self.open_view_tab(tab, window, cx);
    }

    /// Opens a Browser tab at `url` in the selected row (`LOOMFOX_OPEN_URL`, for checking pages).
    pub fn open_url(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let tab = Tab::Browser(cx.new(|cx| BrowserView::new(Some(url), window, cx)));
        self.open_view_tab(tab, window, cx);
    }

    /// Opens a file from the Files panel: Markdown as a Markdown tab, anything else read-only.
    /// A file already open in the selected row switches to its tab.
    fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(set) = self.active_set_mut() {
            let existing = set.tabs.iter().position(|tab| match &tab.tab {
                Tab::Markdown(view) => view.read(cx).path() == path,
                Tab::Viewer(view) => view.read(cx).path() == path,
                _ => false,
            });
            if let Some(ix) = existing {
                set.active = ix;
                self.focus_active(window, cx);
                cx.notify();
                return;
            }
        }
        let mono = self.mono.clone();
        let root = self.current_company().map(|company| company.path.clone());
        let tab = if crate::viewer::is_markdown(&path) {
            Tab::Markdown(cx.new(|cx| MarkdownView::new(path, root, mono, window, cx)))
        } else {
            Tab::Viewer(cx.new(|cx| FileViewer::new(path, mono, cx)))
        };
        self.open_view_tab(tab, window, cx);
    }

    /// Closes tab `ix` of the focused pane.
    fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.layout().map(|layout| layout.focused) {
            self.close_tab_in(pane, ix, window, cx);
        }
    }

    /// Web pages are native views over the window, so GPUI can't draw over them: every page but
    /// the showing one is hidden, and that one too while a menu or dialog is open.
    fn place_browsers(&self, cx: &App) {
        // Every pane's active page shows; none while a tab is dragged (nothing draws over them).
        let showing: Vec<_> = self
            .layout()
            .into_iter()
            .flat_map(|layout| layout.panes.values())
            .filter_map(|pane| pane.active_tab().and_then(OpenTab::browser).map(|view| view.entity_id()))
            .collect();
        let overlay = self.menu.open
            || self.agent_settings.open
            || self.new_fox.open
            || self.profile.open
            || self.tasks.new_task.open
            || self.tasks.new_project.open
            || self.tasks.merge.open
            || self.tasks.discard.open
            || self.tasks.status_open
            || self.tasks.more_open
            || self.panes.tab_menu.is_some()
            || self.panes.pane_menu.is_some()
            || self.panes.rename.open
            || self.commands.open.is_some()
            || self.commands.form.open
            || self.commands.confirm.is_some()
            || self.bar.notice.is_some()
            || self.bar.shortcuts
            || self.new_co.is_some()
            || self.bar.settings.is_some()
            || self.bar.pause_all.is_some()
            || self.plans.open
            || cx.has_active_drag();
        let code = self.mode == CODE_MODE;
        for view in self.tab_sets.values().flat_map(|set| set.tabs()).filter_map(OpenTab::browser) {
            let browser = view.read(cx);
            if code && showing.contains(&view.entity_id()) {
                browser.set_suppressed(overlay);
            } else {
                browser.set_suppressed(true);
            }
        }
    }

    /// The selected row's focused pane.
    fn active_set(&self) -> Option<&TabPane> {
        Some(self.tab_sets.get(self.selected.as_ref()?)?.focused())
    }

    fn active_set_mut(&mut self) -> Option<&mut TabPane> {
        let path = self.selected.clone()?;
        Some(self.tab_sets.get_mut(&path)?.focused_mut())
    }

    /// The selected row's panes.
    fn layout(&self) -> Option<&TabSet> {
        self.tab_sets.get(self.selected.as_ref()?)
    }

    fn layout_mut(&mut self) -> Option<&mut TabSet> {
        let path = self.selected.clone()?;
        self.tab_sets.get_mut(&path)
    }

    fn active_tab(&self) -> Option<&OpenTab> {
        let set = self.active_set()?;
        set.tabs.get(set.active)
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            let handle = tab.focus_handle(cx);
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
        let statuses = self.tab_sets.get(path).into_iter().flat_map(|set| set.tabs().filter_map(|tab| tab.status(cx)));
        SessionStatus::most_urgent(statuses)
    }

    /// The agent shown in a worktree's sidebar line: its first agent tab's, else the shell.
    fn worktree_agent(&self, path: &Path, cx: &App) -> Option<(String, String)> {
        self.tab_sets.get(path).into_iter().flat_map(|set| set.tabs()).filter_map(OpenTab::terminal).find_map(|tab| {
            match tab.read(cx).launch() {
                Launch::Agent(agent) => Some((agent.id.clone(), agent.name.clone())),
                Launch::Shell => None,
            }
        })
    }
}

// Screenshot check hooks.
#[cfg(feature = "screenshot")]
impl Shell {
    /// Types `text` into the active tab.
    pub fn type_into_active(&self, text: &str, cx: &App) {
        if let Some(view) = self.active_tab().and_then(OpenTab::terminal) {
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

    /// The first row whose fox (by id or display name) or branch contains `text`.
    pub fn find_row(&self, text: &str) -> Option<PathBuf> {
        let company = self.current_company();
        let lower = text.to_lowercase();
        self.rows()
            .iter()
            .find(|row| {
                row.fox.as_deref().is_some_and(|fox| {
                    fox.contains(text)
                        || company.is_some_and(|company| company.fox_name(fox).to_lowercase().contains(&lower))
                }) || row.label.contains(text)
            })
            .map(|row| row.path.clone())
    }

    /// The session file of the first tab in the worktree at `path`.
    pub fn session_of(&self, path: &Path, cx: &App) -> Option<PathBuf> {
        self.tab_sets.get(path)?.tabs().find_map(OpenTab::terminal)?.read(cx).session_path().map(Path::to_path_buf)
    }

    /// Opens `path` as the Files panel does.
    /// Drops `paths` on the active terminal, as from Finder.
    pub fn drop_on_terminal(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if let Some(view) = self.active_tab().and_then(OpenTab::terminal).cloned() {
            view.update(cx, |view, cx| view.drop_paths(paths, cx));
        }
    }

    pub fn open_file_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file(path, window, cx);
    }

    pub fn open_kind(&mut self, kind: NewTabKind, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new_tab_kind(kind, window, cx);
    }

    /// In the active Mobile tab, picks the first device whose name contains `needle`.
    /// Returns the device's name, or None while the list is still loading or nothing matches.
    pub fn choose_device(&mut self, needle: &str, cx: &mut Context<Self>) -> Option<String> {
        let Some(Tab::Simulator(view)) = self.active_tab().map(|tab| tab.tab.clone()) else { return None };
        view.update(cx, |view, cx| view.choose_named(needle, cx))
    }

    pub fn select_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.select_worktree(Some(path), window, cx);
    }

    /// Opens Edit profile for the first fox whose id or display name contains `needle`.
    pub fn show_profile(&mut self, needle: &str, window: &mut Window, cx: &mut Context<Self>) {
        let fox = self.current_company().and_then(|company| {
            company.profiles.iter().find(|p| p.id.contains(needle) || p.name.contains(needle)).map(|p| p.id.clone())
        });
        if let Some(fox) = fox {
            self.open_profile(fox, window, cx);
            // The dialog focuses it when first drawn; typed keys may come sooner.
            let handle = gpui::Focusable::focus_handle(self.profile.name.read(cx), cx);
            window.focus(&handle, cx);
        }
    }

    /// Opens New fox's Reports to menu (the dialog must be on screen already).
    pub fn show_reports_menu(&mut self, cx: &mut Context<Self>) {
        self.new_fox.reports_open = true;
        cx.notify();
    }

    /// Opens New fox. With `name`, fills it in (role "tester", the first skill ticked) and
    /// presses Create.
    pub fn show_new_fox(&mut self, name: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new_fox(window, cx);
        let handle = gpui::Focusable::focus_handle(self.new_fox.name.read(cx), cx);
        window.focus(&handle, cx);
        if let Some(name) = name {
            let name = name.to_string();
            self.new_fox.name.update(cx, |input, cx| input.set_text(name, window, cx));
            self.new_fox.role.update(cx, |input, cx| input.set_text("tester", window, cx));
            self.new_fox.memory.update(cx, |input, cx| input.set_text("Made by the screenshot check.", window, cx));
            if let Some(skill) = self.current_company().and_then(|company| company.skills.first()) {
                self.new_fox.skills.insert(skill.name.clone());
            }
            self.create_new_fox(window, cx);
        }
    }

    /// Adds `fox` to the selected project, as "+ Add fox to project" does.
    /// Opens New task for the selected row's project (else the first code project).
    pub fn show_new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self
            .selected_row()
            .map(|row| row.project)
            .or_else(|| self.current_company().and_then(|company| company.code_projects().next().map(|(ix, _)| ix)));
        if let Some(project) = project {
            self.open_new_task(project, window, cx);
        }
    }

    pub fn show_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new_project(window, cx);
    }

    /// Opens project `ix`'s menu (its "⋯" only shows on hover, which the checks can't do).
    pub fn show_project_menu(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.projects.menu = Some(ix);
        cx.notify();
    }

    /// Settings at project `ix`, and Move down for it, as its menu would (the checks can't
    /// click menu items in the sidebar).
    pub fn show_project_settings(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_project_settings(ix, window, cx);
    }

    pub fn move_project_down(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.move_project(ix, 1, cx);
    }

    /// Remove Project… for project `ix`, as its menu would.
    pub fn show_remove_project(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_remove_project(ix, window, cx);
    }

    /// Browse folder… with the folder from `LOOMFOX_SCREENSHOT_PICK_FOLDER`.
    pub fn show_add_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.browse_for_project(window, cx);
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

    /// Opens the Skills & memories sheet of the fox with this id.
    pub fn show_skills_sheet(&mut self, fox: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_skills_sheet(fox.to_string(), window, cx);
    }

    pub fn show_agent_settings(&mut self, cx: &mut Context<Self>) {
        self.open_agent_settings(cx);
    }

    /// Settings › Setup.
    pub fn show_setup_settings(&mut self, cx: &mut Context<Self>) {
        self.open_agent_settings(cx);
        self.onboarding.settings_page = true;
    }

    /// The setup flow at the step of kind `kind`: 0 name, 1 company, 2 path, 3 agents, 4 the CEO
    /// (entrepreneur), 5 skills and memory (coder), 8 done; 6 and 7, the command and the skill,
    /// open on their own.
    pub fn show_setup(&mut self, kind: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_setup(kind, window, cx);
    }

    /// Tabs in the selected worktree: (title, fox).
    /// One line of what is open, for the click checks.
    /// The session host's ids of this window's terminal tabs.
    #[cfg(feature = "screenshot")]
    pub fn hosted_tabs(&self, cx: &App) -> Vec<u64> {
        self.tab_sets
            .values()
            .flat_map(|set| set.tabs())
            .filter_map(|tab| tab.terminal().and_then(|view| view.read(cx).host_id()))
            .collect()
    }

    /// What each of this window's terminal tabs shows.
    #[cfg(feature = "screenshot")]
    pub fn tab_screens(&self, cx: &App) -> Vec<String> {
        self.tab_sets
            .values()
            .flat_map(|set| set.tabs())
            .filter_map(|tab| tab.terminal().and_then(|view| view.read(cx).screen_text()))
            .collect()
    }

    pub fn ui_state(&self, cx: &App) -> String {
        let selected = self.rows().iter().find(|row| Some(&row.path) == self.selected.as_ref());
        format!(
            "menu={} submenu={:?} settings={} new_fox={} reports={} reports_to={} skills={:?} new_task={} \
             new_project={} merge={} discard={} status_menu={} row={} active={} tabs={:?} activity={} options={} \
             add={} project_menu={:?} remove={} collapsed={} view={:?} panes={:?} focused={} tab_menu={:?} \
             pane_menu={:?} setup={} step={} kind={} skip_confirm={} rc_confirm={} replace_confirm={} setup_page={} \
             setup_done={:?} projects={} tab_sets={} settings_project={:?} ps_trusted={:?} org_remove={:?} org_move={:?} np_source={:?} np_trust={} assign_menu={} \
             assign_confirm={} setup_detail={:?} user={:?} you_row={:?} group_edit={:?} welcome_company={:?} zero_counts={} nt={:?} tp={} tp_tab={:?} tp_panel={} nc={:?} mode={} {}",
            self.menu.open,
            self.menu.submenu,
            self.agent_settings.open,
            self.new_fox.open,
            self.new_fox.reports_open,
            self.new_fox.reports_to,
            self.new_fox.skills.iter().collect::<std::collections::BTreeSet<_>>(),
            self.tasks.new_task.open,
            self.tasks.new_project.open,
            self.tasks.merge.open,
            self.tasks.discard.open,
            self.tasks.status_open,
            selected
                .map(|row| match &row.task {
                    Some(task) => format!("task-{}", task.key),
                    None => row.fox.clone().unwrap_or_else(|| "you".into()),
                })
                .unwrap_or_default(),
            self.active_set().map(|set| set.active).unwrap_or_default(),
            self.tab_summary(cx),
            self.activity.showing,
            self.projects.options_open,
            self.projects.add_open,
            self.projects.menu,
            self.projects.remove.open,
            self.company_ui().projects_collapsed,
            self.view_options(),
            self.layout()
                .map(|layout| layout
                    .order()
                    .into_iter()
                    .map(|id| layout.panes[&id].tabs.iter().map(|tab| tab.title(cx)).collect::<Vec<_>>())
                    .collect::<Vec<_>>())
                .unwrap_or_default(),
            self.layout().map(|layout| layout.focused).unwrap_or_default(),
            self.panes.tab_menu,
            self.panes.pane_menu,
            self.onboarding.open,
            self.onboarding.step,
            onboarding::STEPS[self.setup_kind()].to_lowercase().replace(' ', "-"),
            self.onboarding.skip_confirm,
            self.onboarding.rc_confirm,
            self.onboarding.replace_confirm.is_some(),
            self.onboarding.settings_page && self.agent_settings.open,
            self.projects.state.setup.as_ref().map(|record| record.outcome.as_str()),
            self.company_view().map(|company| company.projects.len()).unwrap_or_default(),
            self.tab_sets.len(),
            self.projects.settings_project,
            self.projects
                .settings_project
                .and_then(|ix| self.company_view()?.projects.get(ix))
                .map(|project| project.repo.is_some() && !project.hooks_off),
            self.co.org_remove,
            self.co.org_move,
            self.tasks.new_project.source,
            self.tasks.new_project.trust_hooks,
            self.tasks.assign_menu.is_some(),
            self.tasks.assign_confirm.is_some(),
            self.onboarding.detail,
            self.user_label(),
            self.you_row_label(),
            self.projects.group_edit,
            self.welcome_company_name(cx),
            self.shown_counts(cx).iter().any(|label| onboarding::shows_zero(label)),
            (
                &self.tasks.new_task.fox,
                &self.tasks.new_task.agent,
                self.tasks.new_task.more,
                self.tasks.new_task.open.then(|| self.new_worktree_branch(cx)),
            ),
            match (&self.co.page, &self.tp.data) {
                (companies::Page::Task, Some(data)) => data.task.id.clone().unwrap_or_else(|| data.task.key.clone()),
                (companies::Page::Task, None) => "loading".into(),
                _ => "none".into(),
            },
            self.tp.tab,
            self.tp.panel,
            self.new_co.as_ref().map(|new| new.step),
            self.mode,
            self.install_summary(),
        )
    }

    /// The count lines on screen around the current company (sidebars, status bar, worker
    /// rows, the first step's companies), for the click checks' "no zero counts".
    pub fn shown_counts(&self, cx: &App) -> Vec<String> {
        let Some(company) = self.current_company() else { return Vec::new() };
        let mut labels: Vec<String> = [code_sidebar_subtitle(company), companies::companies_subtitle(company)]
            .into_iter()
            .flatten()
            .collect();
        if !company.foxes.is_empty() {
            labels.push(format!("All {} workers", company.foxes.len()));
        }
        labels.extend(self.worker_lines(cx));
        labels.extend(
            self.companies
                .iter()
                .filter_map(|company| onboarding::company_counts(company.code_projects().count(), company.foxes.len())),
        );
        labels
    }

    /// Reads the folders again now (the screenshot harness's `refresh` step).
    #[cfg(feature = "screenshot")]
    pub fn refresh_now(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
    }

    pub fn tab_summary(&self, cx: &App) -> Vec<(String, Option<String>)> {
        self.active_set()
            .map(|set| set.tabs.iter().map(|tab| (tab.title(cx), tab.fox.clone())).collect())
            .unwrap_or_default()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        if self.onboarding.open && std::mem::take(&mut self.onboarding.needs_focus) {
            window.focus(&self.onboarding.focus, cx);
        }
        self.save_layouts(cx);
        // A tab focused in Code mode isn't drawn in the other modes, and a focus outside the drawn
        // tree leaves every menu item without a handler.
        if self.mode != CODE_MODE
            && (window.focused(cx).is_none()
                || self.tab_sets.values().flat_map(|set| set.tabs()).any(|tab| tab.focus_handle(cx).is_focused(window)))
        {
            window.focus(&self.root_focus, cx);
        }
        self.sync_menus(window, cx);
        self.place_browsers(cx);
        let body = if self.new_co.is_some() {
            self.new_company_page(&theme, window, cx)
        } else if self.mode == MARKET_MODE {
            placeholder_mode(MODES[self.mode], &theme).into_any_element()
        } else if self.companies.is_empty() {
            let root = self.root.as_deref().map(display_path).unwrap_or_else(|| "~/loomfox".into());
            empty_state(
                "No companies yet",
                &format!("Loomfox reads companies from {root}/globes/{{account}}/companies/."),
                &theme,
            )
            .into_any_element()
        } else if self.mode == COMPANIES_MODE {
            self.companies_mode(&theme, window, cx)
        } else if self.agent_settings.open {
            self.settings_page(&theme, cx)
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.rail(&theme, cx))
                .when(self.projects.state.view.sidebar, |this| this.child(self.sidebar(&theme, cx)))
                .child(self.main(&theme, cx))
                .when(self.projects.state.view.files_panel, |this| this.child(self.right_panel(&theme, cx)))
                .into_any_element()
        };
        // New company is the whole page: no status bar or setup card over it.
        let code = self.mode == CODE_MODE && !self.companies.is_empty() && self.new_co.is_none();
        let status_bar = self.projects.state.view.status_bar;
        let dialogs = self.menu_dialogs(&theme, window, cx);
        let root = self.menu_actions(div().track_focus(&self.root_focus), cx);
        root.size_full()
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
            .relative()
            .child(self.top_bar(&theme, cx))
            .child(body)
            .when(code && status_bar, |this| {
                let chip = self.update_chip(&theme, cx);
                let setup = self.setup_chip(&theme, cx);
                this.child(
                    self.footer(&theme, cx)
                        .when_some(setup, |footer, chip| footer.child(chip))
                        .when_some(chip, |footer, chip| footer.child(chip)),
                )
            })
            .children(dialogs)
            .map(|this| match self.update_card(&theme, cx) {
                Some(card) => this.child(card),
                None => this.when_some(self.setup_card(&theme, cx).filter(|_| code), |this, card| this.child(card)),
            })
            .when_some(self.setup_overlay(&theme, cx), |this, overlay| this.child(overlay))
            .child(self.install_sheet(&theme, cx))
    }
}

/// The Code sidebar's line under the company name: its code projects and workers, leaving out
/// what there is none of (None for an empty company).
fn code_sidebar_subtitle(company: &CompanyView) -> Option<String> {
    let projects = company.code_projects().filter(|(_, project)| !project.hidden).count();
    companies::counts(&[(projects, "code project", "code projects"), (company.foxes.len(), "worker", "workers")])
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
            .child(onboarding::probed("top-modes", switcher))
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
                    .child(
                        div()
                            .id("top-search")
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|this| this.text_color(theme.foreground))
                            .child("Search")
                            .child(Kbd::new("⌘K"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::app_menu::Search), cx)),
                    ),
            )
    }
}

fn placeholder_mode(name: &str, theme: &Theme) -> Div {
    let line = "Publish and buy company snapshots. Coming after Companies mode.";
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
                .child(project_tile::company_tile(company, 32.0))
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
                        .leading(icon(PLUS).text_color(theme.muted_foreground))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::app_menu::NewCompany), cx)),
                ),
            )
    }

    fn sidebar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let Some(company) = self.current_company() else {
            return div();
        };
        let subtitle = code_sidebar_subtitle(company);

        // Workers first, then Projects (or the activity list in its place).
        let mut worktrees: Vec<AnyElement> = self.workers_section(theme, cx);
        if self.activity.showing {
            worktrees.push(self.activity_header(theme, cx));
            worktrees.extend(self.activity_body(theme, cx));
        } else {
            worktrees.push(self.projects_header(theme, cx));
            if !self.company_ui().projects_collapsed {
                worktrees.extend(self.worker_chip(theme, cx));
                let notify = self.company_ui().notify;
                if notify {
                    worktrees.extend(self.messages_group(theme, cx));
                }
                // Every project stays listed whatever the worker filter: several workers share one.
                let listed = self.listed_projects();
                if company.projects.is_empty() {
                    worktrees.push(
                        div()
                            .px_2()
                            .py_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_color(theme.foreground).child("No projects yet"))
                            .child(self.first_project_actions("sidebar", cx))
                            .into_any_element(),
                    );
                }
                // Groups first, each with its projects (unless folded), then the projects in none.
                let ui = self.company_ui();
                let shown_project = |this: &Self, worktrees: &mut Vec<AnyElement>, ix: usize, cx: &mut Context<Self>| {
                    let project = &company.projects[ix];
                    worktrees.push(this.project_header(ix, &project.name, project.repo.is_some(), theme, cx));
                    // Bell on: the flat task list; off: each worktree as a card with its agents.
                    worktrees.extend(if notify { this.project_rows(ix, theme, cx) } else { this.worktree_cards(ix, theme, cx) });
                };
                for (group_ix, group) in ui.groups.iter().enumerate() {
                    let members: Vec<usize> = listed
                        .iter()
                        .copied()
                        .filter(|ix| group.projects.contains(&company.projects[*ix].id))
                        .collect();
                    if members.is_empty() {
                        continue;
                    }
                    worktrees.push(self.group_heading(group_ix, &group.name, group.collapsed, theme, cx));
                    if !group.collapsed {
                        for ix in members {
                            shown_project(self, &mut worktrees, ix, cx);
                        }
                    }
                }
                for ix in listed.iter().copied().filter(|ix| ui.group_of(&company.projects[*ix].id).is_none()) {
                    shown_project(self, &mut worktrees, ix, cx);
                }
                worktrees.extend(self.hidden_projects(theme, cx));
            }
        }
        worktrees.push(div().h(px(4.0)).into_any_element());
        worktrees.push(self.profile_dialog(theme, cx));
        worktrees.push(self.skills_sheet_dialog(theme, cx));
        worktrees.push(self.new_worktree_dialog(theme, cx));
        worktrees.push(self.new_project_dialog(theme, cx));
        worktrees.push(self.merge_dialog(theme, cx));
        worktrees.push(self.discard_dialog(theme, cx));
        worktrees.push(self.rename_tab_dialog(cx));
        worktrees.push(self.answer_dialog(theme, cx));
        worktrees.push(self.command_dialog(theme, cx));
        worktrees.push(self.command_confirm_dialog(theme, cx));
        worktrees.push(self.remove_project_dialog(theme, cx));
        worktrees.push(self.assign_confirm_dialog(theme, cx));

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
                    .children(
                        subtitle.map(|line| div().text_xs().text_color(theme.muted_foreground).truncate().child(line)),
                    ),
            )
            .child(
                ScrollArea::new("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(div().flex().flex_col().gap_1().px_2().pb_3().children(worktrees)),
            )
    }

    fn worktree_row(&self, ix: usize, row: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.selected.as_ref() == Some(&row.path);
        let status = self.worktree_status(&row.path, cx);
        let agent = self.worktree_agent(&row.path, cx);
        let main = row.kind == WorktreeKind::Main;
        let profile = row.fox.as_deref().and_then(|fox| self.current_company()?.profile(fox));
        let line = if main {
            format!("your shell · {} · {}", row.label, status.label())
        } else {
            let name = agent.as_ref().map(|(_, name)| name.as_str()).unwrap_or("shell");
            format!("{name} · {}", status.label())
        };
        // The git line: ahead/behind and changes, or why there is none.
        let (git_line, git_color) = if row.kind == WorktreeKind::NotGit {
            ("not a git folder".to_string(), brand::apricot())
        } else if !row.exists {
            ("folder missing".to_string(), brand::apricot())
        } else {
            match self.git.get(&row.path) {
                Some(status) => (status.summary(), theme.muted_foreground),
                None if self.hooks_off_on_old_git(row.project) => {
                    (loomfox_core::git::OLD_GIT_STATUS.to_string(), brand::apricot())
                },
                None => ("…".to_string(), theme.muted_foreground),
            }
        };
        let avatar = match &row.fox {
            None => div()
                .flex_none()
                .size(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .bg(theme.secondary)
                .child(icon(SQUARE_TERMINAL).size(px(14.0)).text_color(theme.muted_foreground))
                .into_any_element(),
            Some(fox) => {
                foxes::fox_avatar(&foxes::display(profile, fox), profile.and_then(|p| p.portrait.as_ref()), 26.0)
            },
        };
        let name = row.fox.as_deref().map(|fox| foxes::display(profile, fox)).unwrap_or_else(|| self.user_label());
        let role = profile.and_then(|p| p.role.clone());
        let path = row.path.clone();
        let probe = format!("row-{}", row.fox.as_deref().unwrap_or("you"));
        div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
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
            .child(profile_target(("row-avatar", ix), row.fox.clone(), avatar, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .min_w_0()
                            .child(profile_target(
                                ("row-name", ix),
                                row.fox.clone(),
                                div()
                                    .flex_none()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(row.fox.is_some(), |this| {
                                        this.hover(|style| style.text_color(brand::apricot()))
                                    })
                                    .child(name)
                                    .into_any_element(),
                                cx,
                            ))
                            .when_some(role, |this, role| {
                                this.child(div().truncate().text_xs().text_color(theme.muted_foreground).child(role))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .when_some(agent.filter(|_| !main), |this, (id, name)| {
                                this.child(menu::agent_mark(&id, &name, 13.0))
                            })
                            .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(line)),
                    )
                    .child(div().truncate().text_size(px(11.0)).text_color(git_color).child(git_line)),
            )
            .child(div().flex_none().size(px(8.0)).rounded_full().bg(status_color(status)))
    }
}

/// A part of a sidebar row (the avatar or the name) that opens Edit profile for the row's fox
/// instead of selecting the row. Your own row has no profile, so its parts stay plain.
fn profile_target(
    id: impl Into<gpui::ElementId>,
    fox: Option<String>,
    child: AnyElement,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let Some(fox) = fox else { return child };
    div()
        .id(id)
        .flex_none()
        .cursor_pointer()
        .child(child)
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_profile(fox.clone(), window, cx);
        }))
        .into_any_element()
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
    /// Add project: what to do first in a company with no projects; opens the add-project menu.
    fn first_project_actions(&self, place: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let probe = format!("{place}-add-project");
        div()
            .flex()
            .pt_1()
            .child(onboarding::probed(
                probe.clone(),
                Button::new(SharedString::from(probe), "Add project")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.projects.add_open = true;
                        cx.notify();
                    })),
            ))
            .into_any_element()
    }

    fn main(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        if self.company_view().is_some_and(|company| company.projects.is_empty()) {
            return div().flex_1().min_w_0().h_full().flex().flex_col().child(self.add_first_project(theme, cx));
        }
        let Some(row) = self.selected_row() else {
            return div().flex_1().min_w_0().h_full().flex().flex_col().child(empty_state(
                "No code projects yet",
                "Give a project a repo/ folder (a git repository) to work on it here.",
                theme,
            ));
        };
        let row = row.clone();
        let header = match &row.task {
            Some(task) => self.task_header(&row, task, theme, cx),
            None => self.fox_header(&row, theme, cx),
        };

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .when_some(self.co.launch_refused.clone(), |this, refusal| {
                this.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .text_sm()
                        .text_color(brand::apricot())
                        .border_b_1()
                        .border_color(theme.border)
                        .child(refusal),
                )
            })
            .children(self.first_task_banner(theme, cx))
            .child(div().flex_1().min_h_0().flex().child(self.panes_view(theme, cx)))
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

/// The tab's mark: an icon for its kind, the agent's letter tile for agents.
fn tab_mark(mark: &Mark, theme: &Theme) -> Div {
    let glyph = match mark {
        Mark::Agent { id, name } => return menu::agent_mark(id, name, 16.0),
        Mark::Shell => SQUARE_TERMINAL,
        Mark::Markdown => FILE_TEXT,
        Mark::File => FILE_CODE,
        Mark::Mobile => SMARTPHONE,
        Mark::Browser => GLOBE,
    };
    div().flex_none().child(icon(glyph).size(px(14.0)).text_color(theme.muted_foreground))
}

/// What the + menu's quick row opens besides a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewTabKind {
    Browser,
    Markdown,
    Mobile,
}

pub(crate) fn display_path(path: &Path) -> String {
    // A task's checkout folder is an implementation detail: shown as "…".
    let text = path
        .iter()
        .map(|part| if part == "worktrees" { std::ffi::OsStr::new("…") } else { part })
        .collect::<PathBuf>()
        .display()
        .to_string();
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

    fn files(&self, _theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let company = self.current_company().map(|company| company.path.clone());
        let code = self.selected_row().filter(|row| row.exists).map(|row| row.path.clone());
        let active = self.active_tab().and_then(|tab| match &tab.tab {
            Tab::Viewer(view) => Some(view.read(cx).path().to_path_buf()),
            Tab::Markdown(view) => Some(view.read(cx).path().to_path_buf()),
            _ => None,
        });
        let known = self.current_company().map_or_else(Default::default, |company| {
            let mut repos: Vec<PathBuf> = company.rows.iter().map(|row| row.path.clone()).collect();
            let mains: Vec<PathBuf> = company.projects.iter().filter_map(|project| project.repo.clone()).collect();
            repos.extend(mains.iter().cloned());
            crate::files_panel::Known { repos, managed: mains }
        });
        self.files.update(cx, |files, cx| files.sync(company, code, active, known, cx));
        let old_git = self.selected_row().is_some_and(|row| self.hooks_off_on_old_git(row.project));
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(old_git, |this| {
                this.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(brand::apricot())
                        .child(format!("{}.", loomfox_core::git::OLD_GIT_STATUS)),
                )
            })
            .child(div().flex_1().min_h_0().child(self.files.clone()))
            .into_any_element()
    }

    /// The project's repository isn't trusted and the installed git is too old to run there.
    fn hooks_off_on_old_git(&self, project: usize) -> bool {
        self.current_company().and_then(|company| company.projects.get(project)).is_some_and(|p| p.hooks_off)
            && loomfox_core::git::too_old_for_untrusted()
    }

    fn footer(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let plans = self.plans_segment(theme, cx);
        let Some(company) = self.current_company() else {
            return div();
        };
        let needs: Vec<String> = company
            .rows
            .iter()
            .filter(|row| self.worktree_status(&row.path, cx) == SessionStatus::NeedsYou)
            .map(|row| {
                let project = company.projects.get(row.project).map(|project| project.name.as_str()).unwrap_or("");
                format!(
                    "{project} · {}",
                    row.fox.as_deref().map(|fox| company.fox_name(fox)).unwrap_or_else(|| "you".into())
                )
            })
            .collect();
        // Nothing waiting and no workers show nothing: no "nothing", no "All 0 workers".
        let needs = (!needs.is_empty()).then(|| needs.join(", "));
        let foxes = company.foxes.len();
        // Up to four faces, overlapping, in front of "All N foxes".
        let faces = div().flex().children(company.profiles.iter().take(4).enumerate().map(|(ix, profile)| {
            div()
                .when(ix > 0, |this| this.ml(px(-4.0)))
                .rounded_full()
                .border_1()
                .border_color(brand::panel())
                .child(foxes::fox_badge(&profile.name, profile.portrait.as_ref(), 16.0))
        }));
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
            .child(plans)
            .child(div().h(px(14.0)).child(Separator::vertical()))
            .child(div().flex_1().min_w_0().flex().gap_1().overflow_hidden().when_some(needs, |this, needs| {
                this.child(div().flex_none().text_color(theme.muted_foreground).child("Needs a look:"))
                    .child(div().min_w_0().truncate().text_color(brand::fox_orange()).child(needs))
            }))
            .when(foxes > 0, |this| {
                this.child(
                    Button::new("all-foxes", format!("All {foxes} worker{}", if foxes == 1 { "" } else { "s" }))
                        .leading(faces)
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .trailing(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.foreground)),
                )
            })
    }
}

impl Shell {
    /// Keeps where the window is, for the next launch to open it there.
    pub fn remember_window(&mut self, saved: crate::window_state::SavedWindow) {
        self.window_save = None;
        if self.projects.state.window != Some(saved) {
            self.projects.state.window = Some(saved);
            self.projects.state.save();
        }
    }
}
