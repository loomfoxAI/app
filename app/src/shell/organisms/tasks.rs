//! Code mode's projects and tasks: the project headers and task rows in the sidebar, the task
//! header above the tabs, and the New task, New project and Merge dialogs.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{AnyElement, Context, Div, Entity, Focusable, FontWeight, Window, div, prelude::*, px};
use loomfox_agents::SessionStatus;
use loomfox_agents::catalog::AgentSpec;
use loomfox_core::project::{self, NewProject, ProjectKind, Source};
use loomfox_core::task::{self, NewTask, TaskError, TaskStatus};

use crate::shell::Shell;
use crate::shell::molecules::foxes::{self, fox_badge, you_avatar};
use crate::tokens::brand;
use crate::data::{self, CompanyView, TaskRow, WorktreeRow};
use crate::tokens::icons::{CHEVRON_DOWN, CHEVRON_RIGHT, ELLIPSIS, GIT_BRANCH, PLUS, icon};
use crate::tabs::Tab;
use crate::shell::organisms::terminal_view::Launch;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dialog::Dialog;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::input::TextInput;

/// A task row's avatar: its worker's portrait, or yours.
const TASK_AVATAR: f32 = 24.0;
use crate::ui::label::Label;
use crate::ui::popover::{Align, Side};
use crate::ui::textarea::Textarea;
use crate::ui::tooltip::Tooltip;
use crate::ui_state::GroupBy;
use loomfox_core::WorktreeKind;

/// The statuses a task can be moved to from its header (Done and Discarded come from Merge and
/// Discard).
const MOVABLE: [TaskStatus; 3] = [TaskStatus::Todo, TaskStatus::Doing, TaskStatus::Review];
/// A group of task rows under a project, with its label (none when not grouped).
type Group<'a> = (Option<String>, Vec<&'a (usize, &'a WorktreeRow)>);
/// The order open tasks are listed in.
const MOVABLE_ORDER: [TaskStatus; 3] = [TaskStatus::Doing, TaskStatus::Review, TaskStatus::Todo];

pub(in crate::shell) struct NewTaskForm {
    pub open: bool,
    pub project: usize,
    pub title: Entity<TextInput>,
    pub body: Entity<TextInput>,
    /// A fox id; None for nobody.
    pub fox: Option<String>,
    /// The agent to start in it; None for a blank terminal.
    pub agent: Option<String>,
    /// Opened from a worker's "New task for {name}": the worker and its agent are already
    /// chosen, so the dialog asks only for the project and the task.
    pub for_worker: bool,
    pub project_open: bool,
    /// Create from: the branch to make it from, the repository's branches, and the one checked
    /// out now.
    pub base: Option<String>,
    pub base_open: bool,
    pub branches: Vec<String>,
    pub current: Option<String>,
    pub advanced: bool,
    /// A sparse checkout of the folders listed in `folders`.
    pub sparse: bool,
    pub folders: Entity<TextInput>,
    /// Create more: stays open for the next one.
    pub more: bool,
    /// The composer's body, focused when a chip in it is clicked, so ⌘↵ still reaches it.
    pub focus: gpui::FocusHandle,
    pub busy: bool,
    pub error: Option<String>,
}

/// Where a new project's files come from, as the dialog offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) enum SourceChoice {
    NewRepo,
    Clone,
    Existing,
    Plain,
}

pub(in crate::shell) struct NewProjectForm {
    pub open: bool,
    pub name: Entity<TextInput>,
    pub url: Entity<TextInput>,
    pub source: SourceChoice,
    /// For an existing folder: code (a git repository) or folder.
    pub kind: ProjectKind,
    pub folder: Option<PathBuf>,
    /// For a clone or an existing git folder: let the repository's own hooks and filters run.
    pub trust_hooks: bool,
    pub busy: bool,
    /// The last clone progress line.
    pub progress: Option<String>,
    pub error: Option<String>,
}

pub(in crate::shell) struct MergeForm {
    pub open: bool,
    /// The task row's folder, which names the row.
    pub path: PathBuf,
    pub commits: Vec<String>,
    pub files: Vec<String>,
    pub dirty: Vec<String>,
    pub commit_all: bool,
    pub busy: bool,
    pub error: Option<String>,
}

pub(in crate::shell) struct DiscardForm {
    pub open: bool,
    pub path: PathBuf,
    /// Uncommitted files, once a discard was refused for them; the next confirm forces.
    pub dirty: Vec<String>,
    /// The branch and how many of its commits its base doesn't have, once a discard was refused
    /// for them; the next confirm deletes it anyway (`git branch -D`).
    pub unmerged: Option<(String, usize)>,
    pub busy: bool,
    pub error: Option<String>,
}

/// Someone a task can go to: a worker id (None for You), name, portrait, and why not, if not.
type Assignee = (Option<String>, String, Option<PathBuf>, Option<&'static str>);

/// Handing a task with a live agent session to someone else: the confirm.
pub(in crate::shell) struct AssignConfirm {
    pub path: PathBuf,
    /// A worker id, or None for You.
    pub to: Option<String>,
    pub name: String,
    pub task: String,
}

pub(in crate::shell) struct TaskUi {
    pub new_task: NewTaskForm,
    pub new_project: NewProjectForm,
    pub merge: MergeForm,
    pub discard: DiscardForm,
    /// The task header's status menu and overflow menu.
    pub status_open: bool,
    pub more_open: bool,
    /// Projects whose Done group is expanded.
    pub done_open: HashSet<usize>,
    /// Worktree cards (by path) folded or unfolded by hand; the rest keep their default.
    pub cards: std::collections::HashMap<PathBuf, bool>,
    /// Agents (by session file) whose background jobs are folded.
    pub jobs_folded: HashSet<PathBuf>,
    /// Each shown session as the poll last read it, off the UI thread (render only reads it).
    pub jobs: std::cell::RefCell<std::collections::HashMap<PathBuf, crate::shell::organisms::agent_cards::JobsSeen>>,
    /// The sessions the cards showed since the poll last looked (true: with their jobs).
    pub jobs_wanted: std::cell::RefCell<std::collections::HashMap<PathBuf, bool>>,
    /// Why the last task action failed, shown in the task header.
    pub error: Option<String>,
    /// "Copied" after Copy branch.
    pub copied: bool,
    /// The task row (by folder) whose Assign menu is open.
    pub assign_menu: Option<PathBuf>,
    pub assign_confirm: Option<AssignConfirm>,
    /// Each task's pull request (by folder) as `gh` last reported it.
    pub prs: std::collections::HashMap<PathBuf, loomfox_core::pr::Pr>,
    /// The task (by folder) whose pull request is being opened.
    pub pr_busy: Option<PathBuf>,
}

impl TaskUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            new_task: NewTaskForm {
                open: false,
                project: 0,
                title: cx.new(|cx| TextInput::new(cx).placeholder("quiet-otter")),
                body: cx.new(|cx| {
                    Textarea::new(cx)
                        .placeholder("What this worktree is for. The agent gets it as its first message.")
                }),
                fox: None,
                agent: None,
                for_worker: false,
                project_open: false,
                base: None,
                base_open: false,
                branches: Vec::new(),
                current: None,
                advanced: false,
                sparse: false,
                folders: cx.new(|cx| TextInput::new(cx).placeholder("Folders, like docs, app/web")),
                more: false,
                focus: cx.focus_handle(),
                busy: false,
                error: None,
            },
            new_project: NewProjectForm {
                open: false,
                name: cx.new(|cx| TextInput::new(cx).placeholder("Project name")),
                url: cx.new(|cx| TextInput::new(cx).placeholder("Repository URL, e.g. https://github.com/you/app.git")),
                // Inline in a company with no projects, a folder you already have comes first.
                source: SourceChoice::Existing,
                kind: ProjectKind::Code,
                folder: None,
                trust_hooks: false,
                busy: false,
                progress: None,
                error: None,
            },
            merge: MergeForm {
                open: false,
                path: PathBuf::new(),
                commits: Vec::new(),
                files: Vec::new(),
                dirty: Vec::new(),
                commit_all: false,
                busy: false,
                error: None,
            },
            discard: DiscardForm { open: false, path: PathBuf::new(), dirty: Vec::new(), unmerged: None, busy: false, error: None },
            status_open: false,
            more_open: false,
            done_open: HashSet::new(),
            cards: Default::default(),
            jobs_folded: HashSet::new(),
            jobs: Default::default(),
            jobs_wanted: Default::default(),
            error: None,
            copied: false,
            assign_menu: None,
            assign_confirm: None,
            prs: std::collections::HashMap::new(),
            pr_busy: None,
        }
    }
}

/// A small muted icon button with a tooltip, as in the project headers. `probe` names it for
/// the click checks.
pub(in crate::shell) fn icon_button(
    id: impl Into<gpui::ElementId>,
    probe: String,
    glyph: &'static [u8],
    tip: String,
    theme: &Theme,
) -> AnyElement {
    let id = id.into();
    let group = gpui::SharedString::from(probe.clone());
    let button = div()
        .on_children_prepainted(move |bounds, _, _| {
            if let Some(bounds) = bounds.last() {
                crate::probe::record(probe.clone(), *bounds);
            }
        })
        .child(
            div()
                .id(id.clone())
                .group(group.clone())
                .flex_none()
                .size(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|style| style.bg(brand::panel_raised()))
                .child(
                    icon(glyph)
                        .size(px(14.0))
                        .text_color(theme.muted_foreground)
                        .group_hover(group, |style| style.text_color(brand::apricot())),
                ),
        );
    Tooltip::new(gpui::ElementId::Name(format!("{id}-tip").into()), tip).trigger(button).into_any_element()
}

pub(in crate::shell) fn error_box(error: String, theme: &Theme) -> Div {
    div()
        .p_2()
        .rounded(px(6.0))
        .border_1()
        .border_color(theme.destructive)
        .text_xs()
        .text_color(theme.destructive)
        .child(error)
}

pub(in crate::shell) fn group_label(label: String, theme: &Theme) -> Div {
    div()
        .px_2()
        .pt_2()
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted_foreground)
        .child(label)
}

/// "↑2 · 3 changed", "clean", or why there is no git line.
pub(in crate::shell) fn git_line(shell: &Shell, row: &WorktreeRow) -> String {
    let task = row.task.as_ref();
    if task.is_some_and(|task| task.archived) {
        return "archived · branch kept".into();
    }
    if !row.exists {
        return match task.map(|task| task.status) {
            Some(TaskStatus::Done) => "merged".into(),
            Some(_) => "not started".into(),
            None => "folder missing".into(),
        };
    }
    if row.kind == loomfox_core::WorktreeKind::NotGit {
        return "not a git folder".into();
    }
    let changed = shell.git.get(&row.path).map(|status| status.changed).unwrap_or(0);
    let ahead = task.and_then(|task| task.ahead).unwrap_or(0);
    match (ahead, changed) {
        (0, 0) => "clean".into(),
        (0, changed) => format!("{changed} changed"),
        (ahead, 0) => format!("↑{ahead}"),
        (ahead, changed) => format!("↑{ahead} · {changed} changed"),
    }
}

impl Shell {
    pub(in crate::shell) fn company_view(&self) -> Option<&CompanyView> {
        self.current_company()
    }

    /// A project's heading: its tile and name, then (on hover, or while its menu is open) fold,
    /// its menu ("⋯"; a right-click opens it too) and New task for code projects.
    pub(in crate::shell) fn project_header(
        &self,
        project: usize,
        name: &str,
        code: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = format!("project-header-{project}");
        let menu_open = self.projects.menu == Some(project);
        let view = self.company_view().and_then(|company| company.projects.get(project));
        let collapsed = view.is_some_and(|view| self.company_ui().collapsed_projects.contains(&view.id));
        // Always shown, before the tile: right while folded, down while open.
        let fold = div()
            .id(("project-fold-trigger", project))
            .flex_none()
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_project_collapsed(project, cx)
            }))
            .child(icon_button(
                ("project-fold", project),
                format!("hdr-collapse-{project}"),
                if collapsed { CHEVRON_RIGHT } else { CHEVRON_DOWN },
                if collapsed { "Expand".into() } else { "Collapse".into() },
                theme,
            ));
        let new_task = div()
            .id(("new-task-trigger", project))
            .on_click(cx.listener(move |this, _, window, cx| this.open_new_task(project, window, cx)))
            .child(icon_button(
                ("new-task-button", project),
                format!("hdr-newtask-{project}"),
                PLUS,
                format!("Create new worktree for {name}"),
                theme,
            ));
        // Fold, menu and New task show on hover, and stay while the menu is open.
        let controls = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .absolute()
            .right(px(4.0))
            .top_0()
            .bottom_0()
            .pl_1()
            .bg(brand::panel_raised())
            .when(!menu_open, |this| this.invisible().group_hover(group.clone(), |s| s.visible()))
            .child(self.project_menu(project, theme, cx))
            .when(code, |this| this.child(new_task));
        div()
            .id(("project-header", project))
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .gap_1()
            .mt_1()
            .pl_1()
            .pr_1()
            .py(px(5.0))
            .rounded(px(6.0))
            .when(menu_open, |this| this.bg(brand::panel_raised()))
            .hover(|style| style.bg(brand::panel_raised()))
            .on_mouse_down(gpui::MouseButton::Right, self.on_project_right_click(project, cx))
            // Dragged onto another project's header, it takes that place.
            .on_drag(DraggedProject { project, name: name.to_string() }, |dragged, _, _, cx| {
                cx.new(|_| dragged.clone())
            })
            .drag_over::<DraggedProject>(|style, _, _, _| style.bg(brand::panel_raised()))
            .on_drop(cx.listener(move |this, dragged: &DraggedProject, _, cx| {
                this.drop_project_on(dragged.project, project, cx)
            }))
            .child(fold)
            .children(view.map(|view| div().flex_none().mr_1().child(crate::shell::molecules::project_tile::project_tile(view, 22.0))))
            .child(div().flex_1().min_w_0().child(self.project_title(project, name, theme, cx)))
            .child(controls)
            .into_any_element()
    }

    /// Folds a project to its header, or unfolds it (kept in ui.json).
    pub(in crate::shell) fn toggle_project_collapsed(&mut self, project: usize, cx: &mut Context<Self>) {
        let Some(id) = self.company_view().and_then(|company| company.projects.get(project)).map(|p| p.id.clone())
        else {
            return;
        };
        self.update_company_ui(
            move |ui| {
                if !ui.collapsed_projects.remove(&id) {
                    ui.collapsed_projects.insert(id);
                }
            },
            cx,
        );
    }

    /// The project's main checkout (or folder): your own shell there, opened by the header's name.
    fn project_main(&self, project: usize) -> Option<&WorktreeRow> {
        self.company_view()?.rows.iter().find(|row| row.project == project && row.fox.is_none() && row.task.is_none())
    }

    /// The name (click: open or focus your shell in the project) and, muted after it, the main
    /// checkout's git summary ("1 changed", "2 ahead").
    fn project_title(&self, project: usize, name: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let main = self.project_main(project);
        let path = main.map(|row| row.path.clone());
        let selected = path.is_some() && path == self.selected;
        let probe = format!("hdr-project-{project}");
        div()
            .min_w_0()
            .flex()
            .items_baseline()
            .gap_2()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
            .child(
                div()
                    .id(("project-name", project))
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if selected { theme.foreground } else { theme.foreground.opacity(0.9) })
                    .when(path.is_some(), |this| {
                        this.cursor_pointer().hover(|style| style.text_color(theme.foreground))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(path) = path.clone() {
                            this.select_worktree(Some(path), window, cx);
                        }
                    }))
                    .child(name.to_string()),
            )
            .into_any_element()
    }

    /// A code project's rows: its tasks in Doing, Review and To do, then Done
    /// (folded, with a count).
    pub(in crate::shell) fn project_rows(&self, project: usize, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(company) = self.company_view() else { return Vec::new() };
        let ui = self.company_ui();
        let Some(project_view) = company.projects.get(project) else { return Vec::new() };
        if ui.collapsed_projects.contains(&project_view.id) {
            return Vec::new();
        }
        let hide_outside = ui.hide_outside.contains(&project_view.id);
        let show_archived = ui.show_archived.contains(&project_view.id);
        let view = self.view_options();
        // The view's filters: only one fox's tasks, and without the work from before tasks.
        let rows: Vec<(usize, &WorktreeRow)> = company
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.project == project)
            .filter(|(_, row)| crate::shell::organisms::workers::shown(&view, row))
            .filter(|(_, row)| !row.task.as_ref().is_some_and(|task| view.hide_legacy && task.legacy))
            .filter(|(_, row)| !(hide_outside && made_outside(row)))
            .collect();
        // Archived tasks only in their own group at the end, and only when asked for.
        let (archived, rows): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|(_, row)| row.task.as_ref().is_some_and(|task| task.archived));
        // Keyed, so a task whose status changes slides to its new group (see `list_motion`).
        let mut out: Vec<(String, AnyElement)> = Vec::new();
        out.extend(self.project_main_row(project, theme, cx).into_iter().map(|row| ("main".to_string(), row)));
        // Your own shell in the project is its header's name now (and Workers › You).
        for (ix, row) in rows.iter().filter(|(_, row)| row.task.is_none() && row.fox.is_some()) {
            out.push((row.path.display().to_string(), self.worktree_row(*ix, row, theme, cx).into_any_element()));
        }
        let rank = |status: TaskStatus| MOVABLE_ORDER.iter().position(|other| *other == status).unwrap_or(usize::MAX);
        let mut open: Vec<&(usize, &WorktreeRow)> = rows
            .iter()
            .filter(|(_, row)| row.task.as_ref().is_some_and(|task| rank(task.status) != usize::MAX))
            .collect();
        open.sort_by_key(|(_, row)| {
            let task = row.task.as_ref();
            (task.map(|task| rank(task.status)), task.and_then(|task| task.n))
        });
        // Groups, each a label and its rows, in order.
        let groups: Vec<Group> = match view.group {
            GroupBy::None => vec![(None, open)],
            GroupBy::Status => MOVABLE_ORDER
                .iter()
                .map(|status| {
                    let group =
                        open.iter().copied().filter(|(_, row)| row.task.as_ref().is_some_and(|t| t.status == *status));
                    (Some(status.label().to_string()), group.collect())
                })
                .collect(),
            GroupBy::Fox => {
                let mut keys: Vec<Option<String>> = company.foxes.iter().cloned().map(Some).collect();
                keys.push(None);
                keys.into_iter()
                    .map(|fox| {
                        let label = fox.as_deref().map(|fox| company.fox_name(fox)).unwrap_or_else(|| "You".into());
                        let group = open.iter().copied().filter(|(_, row)| row.fox == fox);
                        (Some(label), group.collect())
                    })
                    .collect()
            },
        };
        for (label, group) in groups {
            if group.is_empty() {
                continue;
            }
            if let Some(label) = label {
                out.push((format!("group-{label}"), group_label(label, theme).into_any_element()));
            }
            for (ix, row) in group {
                out.push((row.path.display().to_string(), self.task_row(*ix, row, theme, cx).into_any_element()));
            }
        }
        let done: Vec<&(usize, &WorktreeRow)> = rows
            .iter()
            .filter(|(_, row)| row.task.as_ref().is_some_and(|task| task.status == TaskStatus::Done))
            .collect();
        if !done.is_empty() && view.show_done {
            out.push(("group-done".to_string(), group_label(format!("Done · {}", done.len()), theme).into_any_element()));
            for (ix, row) in done {
                out.push((row.path.display().to_string(), self.task_row(*ix, row, theme, cx).into_any_element()));
            }
        } else if !done.is_empty() {
            let open = self.tasks.done_open.contains(&project);
            out.push((
                "done-toggle".to_string(),
                div()
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            crate::probe::record(format!("done-{project}"), *bounds);
                        }
                    })
                    .id(("done-toggle", project))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .pt_2()
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.muted_foreground)
                    .hover(|style| style.text_color(brand::apricot()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.tasks.done_open.remove(&project) {
                            this.tasks.done_open.insert(project);
                        }
                        cx.notify();
                    }))
                    .child(
                        icon(if open { CHEVRON_DOWN } else { CHEVRON_RIGHT })
                            .size(px(12.0))
                            .text_color(theme.muted_foreground),
                    )
                    .child(format!("Done · {}", done.len()))
                    .into_any_element(),
            ));
            if open {
                for (ix, row) in done {
                    out.push((row.path.display().to_string(), self.task_row(*ix, row, theme, cx).into_any_element()));
                }
            }
        }
        if show_archived && !archived.is_empty() {
            out.push(("group-archived".to_string(), group_label(format!("Archived · {}", archived.len()), theme).into_any_element()));
            for (ix, row) in &archived {
                out.push((row.path.display().to_string(), self.task_row(*ix, row, theme, cx).into_any_element()));
            }
        }
        // The sidebar's own gap, between these rows too.
        let list = format!("project-rows-{}-{}", company.path.display(), project_view.id);
        vec![crate::shell::atoms::list_motion::motion_list_gap(&list, out, 4.0, cx)]
    }

    /// How many of project `project`'s tasks are archived (for its menu's Show archived).
    pub(in crate::shell) fn archived_count(&self, project: usize) -> usize {
        self.company_view().map_or(0, |company| {
            company.rows.iter().filter(|row| row.project == project && row.task.as_ref().is_some_and(|task| task.archived)).count()
        })
    }

    /// Whether project `project` has worktrees made outside Loomfox (for its menu's toggle).
    pub(in crate::shell) fn has_outside_worktrees(&self, project: usize) -> bool {
        self.company_view()
            .is_some_and(|company| company.rows.iter().any(|row| row.project == project && made_outside(row)))
    }

    /// The project's main checkout as a row: its branch (or "Detached HEAD @ sha"), a "primary"
    /// badge, and the faces of the workers with work in progress here. A click opens your shell.
    fn project_main_row(&self, project: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let company = self.company_view()?;
        let view = company.projects.get(project)?;
        let main = self.project_main(project)?;
        let path = main.path.clone();
        let selected = self.selected.as_ref() == Some(&path);
        let status = self.worktree_status(&path, cx);
        // Workers with a task in Doing or Review here, each once, in the company's order.
        let mut active: Vec<&str> = Vec::new();
        for row in company.rows.iter().filter(|row| row.project == project) {
            let doing = row.task.as_ref().is_some_and(|task| matches!(task.status, TaskStatus::Doing | TaskStatus::Review));
            if let (true, Some(fox)) = (doing, row.fox.as_deref())
                && !active.contains(&fox)
            {
                active.push(fox);
            }
        }
        // Whole faces only: up to three, then "+N".
        let room = 3;
        let more = active.len().saturating_sub(room);
        let faces = active.iter().take(room).enumerate().map(|(ix, fox)| {
            let profile = company.profile(fox);
            div()
                .flex_none()
                .when(ix > 0, |this| this.ml(px(-6.0)))
                .rounded_full()
                .border_1()
                .border_color(theme.background)
                .child(fox_badge(&foxes::display(profile, fox), profile.and_then(|p| p.portrait.as_ref()), 18.0))
        });
        let branch: AnyElement = match &view.detached {
            Some(_) => div().text_sm().text_color(theme.muted_foreground).child("detached").into_any_element(),
            None => div().text_sm().truncate().child(main.label.clone()).into_any_element(),
        };
        // A detached checkout's chip, whole, on a line of its own under the label.
        let chip = view.detached.as_ref().map(|sha| {
            div()
                .flex()
                .pl(px(13.0))
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(brand::fox_orange().opacity(0.35))
                        .bg(brand::fox_orange().opacity(0.08))
                        .font_family(self.mono.clone())
                        .text_size(px(11.0))
                        .text_color(brand::apricot())
                        .child(format!("Detached HEAD @ {sha}"))
                        .on_children_prepainted({
                            let probe = format!("detached-{project}");
                            move |bounds, _, _| {
                                if let Some(bounds) = bounds.first() {
                                    crate::probe::record(probe.clone(), *bounds);
                                }
                            }
                        }),
                )
        });
        // Its git line ("↑1 · 4 changed"), here rather than squeezing the project's name.
        let summary = Some(main)
            .filter(|row| row.exists && row.kind != WorktreeKind::NotGit)
            .and_then(|row| self.git.get(&row.path))
            .map(|status| status.summary())
            .filter(|summary| !summary.is_empty() && summary != "clean")
            .or_else(|| self.hooks_off_on_old_git(project).then(|| loomfox_core::git::OLD_GIT_STATUS.to_string()));
        let probe = format!("project-main-{project}");
        Some(
            div()
                .on_children_prepainted(move |bounds, _, _| {
                    if let Some(bounds) = bounds.first() {
                        crate::probe::record(probe.clone(), *bounds);
                    }
                })
                .child(
                    div()
                        .id(("project-main", project))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .pl(px(14.0))
                        .pr_2()
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .border_1()
                        .when(selected, |this| this.bg(brand::panel_raised()).border_color(theme.border))
                        .when(!selected, |this| this.border_color(gpui::transparent_black()))
                        .hover(|style| style.bg(brand::panel_raised()))
                        .on_click(cx.listener(move |this, _, window, cx| this.select_worktree(Some(path.clone()), window, cx)))
                        .child(div().flex().items_center().gap(px(6.0)).min_w_0()
                        .child(div().flex_none().size(px(7.0)).rounded_full().bg(crate::shell::status_color(status)))
                        .child(div().min_w_0().flex().child(branch))
                        // A detached checkout isn't on the default branch: no "primary".
                        .when(view.detached.is_none(), |this| this.child(
                            div()
                                .flex_none()
                                .px(px(6.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(theme.border)
                                .text_size(px(10.5))
                                .text_color(theme.muted_foreground)
                                .child("primary"),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .when(summary.is_none(), |this| this.ml(px(-6.0)))
                                .children(summary),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .children(faces)
                                .when(more > 0, |this| {
                                    this.child(
                                        div()
                                            .pl_1()
                                            .text_size(px(11.0))
                                            .text_color(theme.muted_foreground)
                                            .child(format!("+{more}")),
                                    )
                                }),
                        ))
                        .children(chip),
                )
                .into_any_element(),
        )
    }

    /// A task in the sidebar: its title, its fox, the agent and status, the git line and the
    /// status dot.
    fn task_row(&self, ix: usize, row: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let Some(task) = row.task.as_ref() else { return div().id(("task", ix)) };
        let selected = self.selected.as_ref() == Some(&row.path);
        let status = self.worktree_status(&row.path, cx);
        let agent = self.worktree_agent(&row.path, cx);
        let company = self.company_view();
        let profile = row.fox.as_deref().and_then(|fox| company?.profile(fox));
        let who = row.fox.as_deref().map(|fox| foxes::display(profile, fox));
        let agent_name = agent
            .as_ref()
            .map(|(_, name)| name.clone())
            .or_else(|| task.agent.as_ref().map(|id| self.agent_label(id)))
            .unwrap_or_else(|| "no agent".into());
        let line = if row.exists { format!("{agent_name} · {}", status.label()) } else { agent_name };
        let git = git_line(self, row);
        let path = row.path.clone();
        let probe = format!("task-{}", task.key);
        let needs = status.needs_attention();
        let (mark, mail, origin) = self.task_extras(&row.path, cx);
        let key = task.key.clone();
        let mark = mark.map(|(id, name)| crate::shell::pages::onboarding::probed(format!("task-mark-{key}"), crate::shell::atoms::logos::agent_mark(&id, &name, 15.0).flex_none()));
        div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
            .id(("task", ix))
            .group(format!("task-row-{ix}"))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py(px(6.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .border_1()
            .when(selected, |this| this.bg(brand::panel_raised()).border_color(theme.border))
            .when(!selected && needs, |this| this.border_color(brand::fox_orange()))
            .when(!selected && !needs, |this| this.border_color(gpui::transparent_black()))
            .hover(|style| style.bg(brand::panel_raised()))
            .on_click(cx.listener(move |this, _, window, cx| this.select_worktree(Some(path.clone()), window, cx)))
            // Dropped on a worker, it is assigned to them.
            .on_drag(
                crate::shell::organisms::workers::DraggedTask { path: row.path.clone(), title: task.title.clone() },
                |task, _, _, cx| cx.new(|_| task.clone()),
            )
            // Whose task it is, at a glance: several workers share a project.
            .child(div().flex_none().child(match row.fox.as_deref() {
                Some(_) => fox_badge(
                    who.as_deref().unwrap_or_default(),
                    profile.and_then(|p| p.portrait.as_ref()),
                    TASK_AVATAR,
                ),
                None => you_avatar(TASK_AVATAR, theme),
            }))
            .children(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(task.title.clone()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(self.assignee_chip(row, task.key.clone(), who.clone(), theme, cx))
                            .child("·")
                            .child(div().truncate().child(line)),
                    )
                    .child(div().truncate().text_size(px(11.0)).text_color(theme.muted_foreground).child(git))
                    .children(origin.map(|origin| {
                        crate::shell::pages::onboarding::probed(
                            format!("task-origin-{key}"),
                            div().truncate().text_size(px(11.0)).text_color(theme.muted_foreground).child(origin),
                        )
                    })),
            )
            .on_mouse_down(gpui::MouseButton::Right, {
                let path = row.path.clone();
                cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                    this.tasks.assign_menu = Some(path.clone());
                    cx.notify();
                })
            })
            .child(self.assign_menu(ix, row, &task.key, theme, cx))
            .when(mail > 0, |this| this.child(crate::shell::pages::onboarding::probed(format!("task-unread-{}", task.key), crate::shell::organisms::agent_cards::task_unread_dot())))
            .child(div().flex_none().size(px(8.0)).rounded_full().bg(crate::shell::status_color(status)))
    }

    /// "You" or the worker's name on a task row: clicking it opens Assign to.
    fn assignee_chip(
        &self,
        row: &WorktreeRow,
        key: String,
        who: Option<String>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = row.path.clone();
        let probe = format!("task-chip-{key}");
        let name = who.unwrap_or_else(|| "You".into());
        div()
            .flex_none()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
            .child(
                div()
                    .id(gpui::SharedString::from(format!("task-chip-{key}")))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|style| style.text_color(theme.foreground))
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.tasks.assign_menu = Some(path.clone());
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    /// ⋯ on a task row (shown on hover, or while open): Assign to You or a worker.
    fn assign_menu(
        &self,
        ix: usize,
        row: &WorktreeRow,
        key: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.tasks.assign_menu.as_ref() == Some(&row.path);
        let probe = format!("task-menu-{key}");
        let trigger = div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
            .child(
                div()
                    .id(("task-menu-trigger", ix))
                    .size(px(20.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(brand::panel()))
                    .when(!open, |this| this.invisible().group_hover(format!("task-row-{ix}"), |s| s.visible()))
                    .child(icon(ELLIPSIS).size(px(14.0)).text_color(theme.muted_foreground)),
            );
        let mut menu = DropdownMenu::new(("task-menu", ix), open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(240.0))
            .trigger(trigger)
            .on_open_change(cx.listener({
                let path = row.path.clone();
                move |this, open: &bool, _, cx| {
                    this.tasks.assign_menu = open.then(|| path.clone());
                    cx.notify();
                }
            }))
            .label("Assign to");
        let Some(company) = self.company_view() else { return menu.into_any_element() };
        let mut people: Vec<Assignee> = vec![(None, "You".into(), None, None)];
        people.extend(
            company
                .profiles
                .iter()
                .map(|fox| (Some(fox.id.clone()), fox.name.clone(), fox.portrait.clone(), fox.blocked)),
        );
        for (to, name, portrait, blocked) in people {
            let current = row.fox == to;
            let badge = match &to {
                Some(_) => fox_badge(&name, portrait.as_ref(), 16.0),
                None => you_avatar(16.0, theme),
            };
            let path = row.path.clone();
            let label = name.clone();
            // The reason it can't take tasks, in the row itself.
            let shown = match blocked {
                Some(reason) => format!("{name} · {reason}"),
                None => name,
            };
            let item = MenuItem::new(shown).icon(badge).checked(current).disabled(blocked.is_some());
            menu = menu.item(item.on_select(cx.listener(move |this, _, window, cx| {
                this.tasks.assign_menu = None;
                this.assign_task(path.clone(), to.clone(), label.clone(), window, cx);
            })));
        }
        let path = row.path.clone();
        let muted = self.is_muted(&path);
        menu.separator()
            .item(MenuItem::new(if muted { "Unmute Notifications" } else { "Mute Notifications" }).on_select(cx.listener(
                move |this, _, _, cx| {
                    this.tasks.assign_menu = None;
                    this.toggle_mute(&path, cx);
                },
            )))
            .into_any_element()
    }

    /// Assigns the task at `path` to `to` (None: You). A started task with a live agent asks
    /// first; its session is never stopped here.
    pub(in crate::shell) fn assign_task(
        &mut self,
        path: PathBuf,
        to: Option<String>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.company_view().and_then(|company| company.rows.iter().find(|row| row.path == path)) else {
            return;
        };
        if row.fox == to {
            cx.notify();
            return;
        }
        let task = row.task.as_ref().map(|task| task.title.clone()).unwrap_or_default();
        if row.exists && self.worktree_agent(&path, cx).is_some() {
            self.tasks.assign_confirm = Some(AssignConfirm { path, to, name, task });
            cx.notify();
            return;
        }
        self.task_action(path, window, cx, move |project, item| task::assign(project, item, to.as_deref()));
    }

    pub(in crate::shell) fn assign_confirm_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let confirm = self.tasks.assign_confirm.as_ref();
        let name = confirm.map(|confirm| confirm.name.clone()).unwrap_or_default();
        let task = confirm.map(|confirm| confirm.task.clone()).unwrap_or_default();
        let who = if confirm.is_some_and(|confirm| confirm.to.is_none()) { "You".to_string() } else { name.clone() };
        let body = div().text_sm().text_color(theme.muted_foreground).child(format!(
            "{who} will take over \u{201c}{task}\u{201d}. The current session keeps running until you stop it."
        ));
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("assign-footer-", &bounds))
            .child(Button::new("assign-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.tasks.assign_confirm = None;
                    cx.notify();
                },
            )))
            .child(Button::new("assign-confirm", format!("Assign to {who}")).on_click(cx.listener(
                |this, _, window, cx| {
                    let Some(confirm) = this.tasks.assign_confirm.take() else { return };
                    let to = confirm.to;
                    this.task_action(confirm.path, window, cx, move |project, item| {
                        task::assign(project, item, to.as_deref())
                    });
                },
            )));
        Dialog::new("assign-confirm", confirm.is_some())
            .width(px(460.0))
            .title(format!("Hand this task to {who}?"))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.tasks.assign_confirm = None;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }

    /// An agent's display name from its catalog id.
    pub(in crate::shell) fn agent_label(&self, id: &str) -> String {
        self.agents.specs.iter().find(|spec| spec.id == id).map(|spec| spec.name.clone()).unwrap_or_else(|| id.into())
    }

    /// The agents found on this machine, in catalog order.
    pub(in crate::shell) fn installed_agents(&self) -> Vec<AgentSpec> {
        self.agents
            .specs
            .iter()
            .filter(|spec| self.agents.found.get(&spec.command).is_some_and(Option::is_some))
            .cloned()
            .collect()
    }

    /// The project (its core view) and task of a row.
    fn task_parts(&self, path: &PathBuf) -> Option<(loomfox_core::Project, WorktreeRow, Vec<String>)> {
        let company = self.company_view()?;
        let row = company.rows.iter().find(|row| &row.path == path)?.clone();
        let project = company.projects.get(row.project)?;
        Some((loomfox_core::Project::open(project.path.clone()), row, company.foxes.clone()))
    }

    // Actions.

    pub(in crate::shell) fn open_new_task(&mut self, project: usize, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self
            .agents
            .default_agent()
            .map(|spec| spec.id)
            .or_else(|| self.installed_agents().first().map(|spec| spec.id.clone()));
        let form = &mut self.tasks.new_task;
        form.open = true;
        form.agent = agent;
        form.for_worker = false;
        form.project_open = false;
        form.base_open = false;
        form.advanced = false;
        form.sparse = false;
        form.busy = false;
        form.error = None;
        self.reset_new_worktree_fields(window, cx);
        self.pick_new_worktree_project(project, window, cx);
        self.assign_new_worktree(None, cx);
        let handle = self.tasks.new_task.title.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// A new name (all selected, to keep or type over), and an empty note and folder list.
    fn reset_new_worktree_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos() as u64)
            .unwrap_or_default();
        let form = &self.tasks.new_task;
        form.title.update(cx, |input, cx| {
            input.set_text(crate::shell::organisms::new_worktree::random_name(seed), window, cx);
            input.select_all(window, cx);
        });
        for input in [&form.body, &form.folders] {
            input.update(cx, |input, cx| input.set_text("", window, cx));
        }
    }

    pub(in crate::shell) fn create_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.company_view() else { return };
        let form = &self.tasks.new_task;
        let Some(project) = company.projects.get(form.project) else { return };
        let project = loomfox_core::Project::open(project.path.clone());
        let code = project.repo().is_some();
        let new = NewTask {
            title: form.title.read(cx).text().trim().to_string(),
            body: form.body.read(cx).text().trim().to_string(),
            fox: form.fox.clone(),
            agent: form.agent.clone(),
            base: form.base.clone().filter(|_| code),
            branch: code.then(|| self.new_worktree_branch(cx)),
            goal: None,
            parent: None,
            deps: Vec::new(),
            sparse: if code && form.sparse {
                form.folders
                    .read(cx)
                    .text()
                    .split([',', ' ', '\n'])
                    .map(str::trim)
                    .filter(|folder| !folder.is_empty())
                    .map(str::to_string)
                    .collect()
            } else {
                Vec::new()
            },
        };
        if new.title.is_empty() {
            self.tasks.new_task.error = Some("Give it a name.".into());
            cx.notify();
            return;
        }
        if form.sparse && new.sparse.is_empty() && code {
            self.tasks.new_task.error = Some("List the folders to check out, or turn off Sparse checkout.".into());
            cx.notify();
            return;
        }
        let more = form.more;
        let spec = form.agent.as_deref().and_then(|id| self.agents.specs.iter().find(|spec| spec.id == id).cloned());
        let root = self.root.clone();
        self.tasks.new_task.busy = true;
        self.tasks.new_task.error = None;
        cx.notify();
        let setup_project = project.clone();
        let job = cx.background_executor().spawn(async move {
            let made = task::create(&project, &new)?;
            let (made, note) = task::start_noting(&project, &made)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((made, note, companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.tasks.new_task.busy = false;
                match result {
                    Ok((made, note, companies, git)) => {
                        this.tasks.new_task.open = more;
                        this.apply(companies, git, cx);
                        let path = this.row_path(&made.dir).unwrap_or(made.dir.clone());
                        let launch = match spec {
                            Some(spec) => Launch::Agent(with_prompt(spec, &made.title, &made.body)),
                            None => Launch::Shell,
                        };
                        // Started from an older copy of origin: one line saying so.
                        this.tasks.error = this.run_worktree_setup(&setup_project, &made, cx).or(note);
                        this.open_tab(&path, launch, made.fox.clone(), cx);
                        if more {
                            // Create more: the same project, worker and agent, a new name.
                            this.reset_new_worktree_fields(window, cx);
                        } else {
                            this.select_worktree(Some(path), window, cx);
                        }
                    },
                    Err(error) => this.tasks.new_task.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs a task action off the UI thread, then reloads; errors show in the task header.
    pub(in crate::shell) fn task_action(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&loomfox_core::Project, &task::Task) -> Result<task::Task, String> + Send + 'static,
    ) {
        self.task_action_then(path, window, cx, action, |_, _, _| {});
    }

    /// [`Self::task_action`], then `after` with the task as the action left it.
    fn task_action_then(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&loomfox_core::Project, &task::Task) -> Result<task::Task, String> + Send + 'static,
        after: impl FnOnce(&mut Self, &task::Task, &mut Context<Self>) + 'static,
    ) {
        let Some((project, row, foxes)) = self.task_parts(&path) else { return };
        let Some(key) = row.task.map(|task| task.key) else { return };
        let root = self.root.clone();
        self.tasks.error = None;
        self.tasks.status_open = false;
        self.tasks.more_open = false;
        let job = cx.background_executor().spawn(async move {
            let item = task::get(&project, &foxes, &key)?;
            let done = action(&project, &item)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((done, companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((done, companies, git)) => {
                        this.apply(companies, git, cx);
                        let path = this.row_path(&done.dir).unwrap_or(done.dir.clone());
                        this.select_worktree(Some(path), window, cx);
                        after(this, &done, cx);
                    },
                    Err(error) => this.tasks.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Archive: the task's folder goes (refused while it has uncommitted changes) and its tabs
    /// close; the branch stays, and the task leaves the board.
    fn archive_task(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, row, foxes)) = self.task_parts(&path) else { return };
        let Some(key) = row.task.map(|task| task.key) else { return };
        let root = self.root.clone();
        self.tasks.error = None;
        self.tasks.more_open = false;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let item = task::get(&project, &foxes, &key).map_err(TaskError::Message)?;
            task::archive(&project, &item, false)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, TaskError>((companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((companies, git)) => {
                        if let Some(set) = this.tab_sets.remove(&path) {
                            for tab in set.panes.into_values().flat_map(|pane| pane.tabs) {
                                if let Some(view) = tab.terminal() {
                                    view.update(cx, |view, _| view.close());
                                }
                            }
                        }
                        this.apply(companies, git, cx);
                        let first = this.rows().first().map(|row| row.path.clone());
                        this.select_worktree(first, window, cx);
                    },
                    Err(TaskError::Dirty(files)) => {
                        this.tasks.error = Some(format!(
                            "Commit or discard its uncommitted changes before archiving: {}.",
                            files.join(", ")
                        ))
                    },
                    Err(error) => this.tasks.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Unarchive: back on the board, its folder made again from its branch (with the
    /// project's setup, as for a new one).
    fn unarchive_task(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, _, _)) = self.task_parts(&path) else { return };
        self.task_action_then(path, window, cx, task::unarchive, move |this, done, cx| {
            if done.started() {
                this.tasks.error = this.run_worktree_setup(&project, done, cx);
            }
        });
    }

    fn start_task(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Only a worktree made now gets the project's setup, not one already there.
        let Some((project, row, _)) = self.task_parts(&path) else { return };
        let fresh = !row.exists;
        self.task_action_then(path, window, cx, task::start, move |this, done, cx| {
            if fresh {
                this.tasks.error = this.run_worktree_setup(&project, done, cx);
            }
        });
    }

    /// Runs `project`'s setup command in the worktree just made for `made`, in a tab named
    /// Setup there (its exit shows as the tab's status; a failure marks the worktree). Returns
    /// why it didn't run, when there is a command that didn't.
    pub(in crate::shell) fn run_worktree_setup(
        &mut self,
        project: &loomfox_core::Project,
        made: &task::Task,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        use loomfox_core::worktree_setup::{Plan, plan};
        let command = match plan(project) {
            Plan::Nothing => return None,
            Plan::Untrusted => {
                return Some(
                    "Setup didn't run. Trust this project to run its setup: Settings, the project, Agent folder trust."
                        .into(),
                );
            },
            Plan::Changed => {
                return Some(
                    "Setup didn't run: it was changed outside Settings. Review it in the project's settings.".into(),
                );
            },
            Plan::Run(command) => command,
        };
        let path = self.row_path(&made.dir).unwrap_or(made.dir.clone());
        let mut env = std::collections::HashMap::new();
        if let Some(company) = self.company_view() {
            env.insert("LOOMFOX_COMPANY".to_string(), company.name.clone());
        }
        env.insert("LOOMFOX_PROJECT".to_string(), project.id.clone());
        env.insert("LOOMFOX_TASK".to_string(), made.key.clone());
        if let Some(repo) = project.repo() {
            env.insert("LOOMFOX_REPO".to_string(), repo.to_string_lossy().into_owned());
        }
        let mono = self.mono.clone();
        let dir = made.dir.clone();
        let view = cx.new(|cx| {
            crate::shell::organisms::terminal_view::TerminalView::command("Setup".into(), command, dir, env, mono, cx)
        });
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&view, |this, _, _: &crate::shell::organisms::terminal_view::Exited, cx| this.refresh(cx)).detach();
        self.push_tab(&path, crate::tabs::OpenTab { tab: Tab::Terminal(view), fox: None, name: Some("Setup".into()) }, cx);
        cx.notify();
        None
    }

    fn move_task(&mut self, path: PathBuf, status: TaskStatus, window: &mut Window, cx: &mut Context<Self>) {
        self.task_action(path, window, cx, move |project, item| task::set_status(project, item, status));
    }

    pub(in crate::shell) fn open_discard(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.tasks.more_open = false;
        self.tasks.discard = DiscardForm { open: true, path, dirty: Vec::new(), unmerged: None, busy: false, error: None };
        cx.notify();
    }

    /// Discards the task; refused while its folder has uncommitted changes, until confirmed
    /// again with those files shown.
    fn confirm_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.tasks.discard.path.clone();
        let force = !self.tasks.discard.dirty.is_empty() || self.tasks.discard.unmerged.is_some();
        let Some((project, row, foxes)) = self.task_parts(&path) else { return };
        let Some(key) = row.task.map(|task| task.key) else { return };
        let root = self.root.clone();
        self.tasks.discard.busy = true;
        self.tasks.discard.error = None;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let item = task::get(&project, &foxes, &key).map_err(TaskError::Message)?;
            task::discard(&project, &item, force)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, TaskError>((companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.tasks.discard.busy = false;
                match result {
                    Ok((companies, git)) => {
                        this.tasks.discard.open = false;
                        // Only now: the programs in the removed folder have nothing left to do.
                        if let Some(set) = this.tab_sets.remove(&path) {
                            for tab in set.panes.into_values().flat_map(|pane| pane.tabs) {
                                if let Some(view) = tab.terminal() {
                                    view.update(cx, |view, _| view.close());
                                }
                            }
                        }
                        this.apply(companies, git, cx);
                        let first = this.rows().first().map(|row| row.path.clone());
                        this.select_worktree(first, window, cx);
                    },
                    Err(TaskError::Dirty(files)) => this.tasks.discard.dirty = files,
                    Err(TaskError::Unmerged { branch, commits, dirty }) => {
                        this.tasks.discard.unmerged = Some((branch, commits));
                        this.tasks.discard.dirty = dirty;
                    },
                    Err(error) => this.tasks.discard.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Review changes: a diff tab with the task's changes against its base.
    pub(in crate::shell) fn review_changes(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, row, _)) = self.task_parts(&path) else { return };
        let Some(info) = row.task.clone() else { return };
        let item = task_of(&row, &info);
        let mono = self.mono.clone();
        let job = cx.background_executor().spawn(async move { task::diff(&project, &item) });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(files) => {
                        let title = format!("Changes · {}", files.len());
                        let view = cx.new(|cx| crate::shell::organisms::diff_view::DiffView::new(title, &files, mono, cx));
                        this.open_view_tab(Tab::Diff(view), window, cx);
                    },
                    Err(error) => this.tasks.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Open pull request: pushes the task's branch and opens its pull request with `gh`, off the
    /// UI thread; what went wrong (no gh, signed out, uncommitted work) shows in the header.
    pub(in crate::shell) fn open_pull_request(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some((project, row, _)) = self.task_parts(&path) else { return };
        let Some(info) = row.task.clone() else { return };
        let item = task_of(&row, &info);
        self.tasks.pr_busy = Some(path.clone());
        self.tasks.error = None;
        cx.notify();
        let root = self.root.clone();
        let job = cx.background_executor().spawn(async move {
            let (_, pr) = loomfox_core::pr::open(&project, &item)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((pr, companies, git))
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.tasks.pr_busy = None;
                match result {
                    Ok((pr, companies, git)) => {
                        this.tasks.prs.insert(path.clone(), pr);
                        this.apply(companies, git, cx);
                    },
                    Err(error) => this.tasks.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Follows the current company's pull requests slowly: their state and checks, and a task
    /// whose pull request merged on GitHub goes Done (then the board reloads).
    pub(in crate::shell) fn watch_pull_requests(&mut self, cx: &mut Context<Self>) {
        let every = std::env::var("LOOMFOX_PR_POLL_MS")
            .ok()
            .filter(|_| cfg!(feature = "screenshot"))
            .and_then(|ms| ms.parse().ok())
            .map(std::time::Duration::from_millis)
            .unwrap_or(std::time::Duration::from_secs(90));
        cx.spawn(async move |this, cx| {
            loop {
                let Ok((asks, root)) = this.update(cx, |this, _| {
                    let asks: Vec<(PathBuf, loomfox_core::Project, task::Task)> = this
                        .company_view()
                        .map(|company| {
                            company
                                .rows
                                .iter()
                                .filter(|row| row.task.as_ref().is_some_and(|task| task.pr.is_some()))
                                .filter_map(|row| {
                                    let project = company.projects.get(row.project)?;
                                    let item = task_of(row, row.task.as_ref()?);
                                    Some((row.path.clone(), loomfox_core::Project::open(project.path.clone()), item))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    (asks, this.root.clone())
                }) else {
                    return;
                };
                if !asks.is_empty() {
                    let seen = cx
                        .background_executor()
                        .spawn(async move {
                            let mut merged = false;
                            let mut seen = Vec::new();
                            for (path, project, item) in asks {
                                if let Ok((after, Some(pr))) = loomfox_core::pr::sync(&project, &item) {
                                    merged |= after.status != item.status;
                                    seen.push((path, pr));
                                }
                            }
                            let reload = merged.then(|| {
                                let companies = data::load(root);
                                let git = data::statuses(&companies);
                                (companies, git)
                            });
                            (seen, reload)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        let (seen, reload) = seen;
                        this.tasks.prs.extend(seen);
                        if let Some((companies, git)) = reload {
                            this.apply(companies, git, cx);
                        }
                        cx.notify();
                    });
                }
                cx.background_executor().timer(every).await;
            }
        })
        .detach();
    }

    /// Merge…: what would be merged, in a confirm dialog.
    pub(in crate::shell) fn open_merge(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, row, _)) = self.task_parts(&path) else { return };
        let Some(info) = row.task.clone() else { return };
        let item = task_of(&row, &info);
        let dir = row.path.clone();
        let form = &mut self.tasks.merge;
        form.open = true;
        form.path = path;
        form.commits.clear();
        form.files.clear();
        form.dirty.clear();
        form.commit_all = false;
        form.busy = true;
        form.error = None;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let (commits, files) = task::merge_preview(&project, &item)?;
            let dirty = if dir.is_dir() { loomfox_core::git::dirty_files(&dir)? } else { Vec::new() };
            Ok::<_, String>((commits, files.into_iter().map(|file| file.path).collect::<Vec<_>>(), dirty))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                let form = &mut this.tasks.merge;
                form.busy = false;
                match result {
                    Ok((commits, files, dirty)) => {
                        form.commits = commits;
                        form.files = files;
                        form.commit_all = !dirty.is_empty();
                        form.dirty = dirty;
                    },
                    Err(error) => form.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.tasks.merge.path.clone();
        let commit_all = self.tasks.merge.commit_all;
        let Some((project, row, foxes)) = self.task_parts(&path) else { return };
        let Some(key) = row.task.map(|task| task.key) else { return };
        let root = self.root.clone();
        self.tasks.merge.busy = true;
        self.tasks.merge.error = None;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let item = task::get(&project, &foxes, &key).map_err(TaskError::Message)?;
            let done = task::merge(&project, &item, commit_all)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, TaskError>((done, companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.tasks.merge.busy = false;
                match result {
                    Ok((done, companies, git)) => {
                        this.tasks.merge.open = false;
                        // The task's folder is gone: so are its tabs' programs' working folder.
                        if let Some(set) = this.tab_sets.remove(&path) {
                            for tab in set.panes.into_values().flat_map(|pane| pane.tabs) {
                                if let Some(view) = tab.terminal() {
                                    view.update(cx, |view, _| view.close());
                                }
                            }
                        }
                        this.apply(companies, git, cx);
                        let path = this.row_path(&done.dir).unwrap_or(done.dir);
                        this.select_worktree(Some(path), window, cx);
                    },
                    Err(TaskError::Dirty(files)) => {
                        this.tasks.merge.dirty = files;
                        this.tasks.merge.error =
                            Some("The task folder has uncommitted changes. Tick Commit all to include them.".into());
                    },
                    Err(error) => {
                        let text = format!("Merge stopped: {error}");
                        this.log_activity(&path, crate::activity::Kind::MergeFailed, text, None, None);
                        this.tasks.merge.error = Some(error.to_string());
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Create new project…: a name, then a git repository or a plain folder.
    pub(in crate::shell) fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_project_form(SourceChoice::NewRepo, window, cx);
        let handle = self.tasks.new_project.name.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    /// Clone from URL…: one field, and the hooks box.
    pub(in crate::shell) fn open_clone_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_project_form(SourceChoice::Clone, window, cx);
        let handle = self.tasks.new_project.url.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn reset_project_form(&mut self, source: SourceChoice, window: &mut Window, cx: &mut Context<Self>) {
        let form = &mut self.tasks.new_project;
        form.open = true;
        form.source = source;
        form.kind = ProjectKind::Code;
        form.folder = None;
        form.trust_hooks = false;
        form.busy = false;
        form.progress = None;
        form.error = None;
        for input in [&form.name, &form.url] {
            input.update(cx, |input, cx| input.set_text("", window, cx));
        }
        cx.notify();
    }

    /// The project's name from its source: the chosen folder's name, or the repository's in a
    /// clone URL ("https://github.com/acme/site.git" → "site").
    fn derived_project_name(&self, cx: &gpui::App) -> Option<String> {
        let form = &self.tasks.new_project;
        match form.source {
            SourceChoice::Existing => {
                form.folder.as_ref()?.file_name().map(|name| name.to_string_lossy().into_owned())
            },
            SourceChoice::Clone => repo_name(&form.url.read(cx).text()),
            SourceChoice::NewRepo | SourceChoice::Plain => None,
        }
    }

    /// The name a clone or an existing folder gets: its source's, with " 2", " 3"… after it when
    /// the company already has a project of that name (or folder).
    fn sourced_project_name(&self, cx: &gpui::App) -> Option<String> {
        let base = self.derived_project_name(cx)?;
        let projects = self.company_view().map(|company| company.projects.as_slice()).unwrap_or_default();
        let taken = |name: &str| {
            let id = loomfox_core::fox::slug(name);
            projects.iter().any(|project| project.name.eq_ignore_ascii_case(name) || project.id == id)
        };
        (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") }).find(|name| !taken(name))
    }

    /// The URL changed: the line saying the clone's name follows it.
    pub(in crate::shell) fn follow_project_source(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub(in crate::shell) fn create_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.company_view() else { return };
        let company_path = company.path.clone();
        let form = &self.tasks.new_project;
        // A clone or an existing folder is named for its source (there is no Name field); the
        // others by what was typed.
        let name = match form.source {
            SourceChoice::Clone | SourceChoice::Existing => self.sourced_project_name(cx).unwrap_or_default(),
            SourceChoice::NewRepo | SourceChoice::Plain => form.name.read(cx).text().trim().to_string(),
        };
        let source = match form.source {
            SourceChoice::NewRepo => Source::Init,
            SourceChoice::Clone => Source::Clone(form.url.read(cx).text().trim().to_string()),
            SourceChoice::Existing => match &form.folder {
                Some(folder) => Source::Existing(folder.clone()),
                None => {
                    self.tasks.new_project.error = Some("Choose a folder.".into());
                    cx.notify();
                    return;
                },
            },
            SourceChoice::Plain => Source::Empty,
        };
        // Only where the box showed: a clone, or an existing folder that is a repository.
        let trust_hooks = form.trust_hooks
            && match form.source {
                SourceChoice::Clone => true,
                SourceChoice::Existing => form.kind == ProjectKind::Code,
                SourceChoice::NewRepo | SourceChoice::Plain => false,
            };
        let new = NewProject { name, kind: form.kind, source, lead: None, trust_hooks };
        let root = self.root.clone();
        self.tasks.new_project.busy = true;
        self.tasks.new_project.error = None;
        self.tasks.new_project.progress = None;
        cx.notify();
        let (sender, receiver) = std::sync::mpsc::channel::<String>();
        let job = cx.background_executor().spawn(async move {
            let made = project::create_project(&company_path, &new, &mut |line| {
                let _ = sender.send(line.to_string());
            })?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((made, companies, git))
        });
        // Clone progress: the latest line, a few times a second.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                let mut last = None;
                loop {
                    match receiver.try_recv() {
                        Ok(line) => last = Some(line),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                    }
                }
                if let Some(line) = last
                    && this
                        .update(cx, |this, cx| {
                            this.tasks.new_project.progress = Some(line);
                            cx.notify();
                        })
                        .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.tasks.new_project.busy = false;
                match result {
                    Ok((made, companies, git)) => {
                        this.tasks.new_project.open = false;
                        this.apply(companies, git, cx);
                        if let Some(repo) = made.repo() {
                            let path = this.row_path(&repo).unwrap_or(repo);
                            this.select_worktree(Some(path), window, cx);
                        }
                    },
                    Err(error) => {
                        // Browse folder… creates without a dialog: this one says why it didn't.
                        this.tasks.new_project.open = true;
                        this.tasks.new_project.error = Some(error);
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    // The task header.

    /// Above the tabs when a task is selected: its title and status, its fox, branch and git
    /// line, and what can be done with it.
    pub(in crate::shell) fn task_header(&self, row: &WorktreeRow, task: &TaskRow, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let company = self.company_view();
        let profile = row.fox.as_deref().and_then(|fox| company?.profile(fox));
        let path = row.path.clone();
        let started = row.exists;
        let changed = self.git.get(&row.path).map(|status| status.changed).unwrap_or(0);
        let has_changes = changed > 0 || task.ahead.unwrap_or(0) > 0;
        let turn_over = matches!(self.worktree_status(&row.path, cx), SessionStatus::Ready | SessionStatus::Idle)
            && self.worktree_agent(&row.path, cx).is_some();
        let pill_color = match task.status {
            TaskStatus::Doing => brand::working(),
            TaskStatus::Review => brand::apricot(),
            TaskStatus::Todo | TaskStatus::Done | TaskStatus::Discarded => theme.muted_foreground,
        };
        let mut status_menu = DropdownMenu::new("task-status", self.tasks.status_open)
            .side(Side::Bottom)
            .align(Align::Start)
            .width(px(160.0))
            .trigger(
                div()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("th-status-", &bounds))
                    .id("task-status-pill")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .h(px(22.0))
                            .rounded_full()
                            .border_1()
                            .border_color(pill_color)
                            .text_xs()
                            .text_color(pill_color)
                            .cursor_pointer()
                            .child(task.status.label())
                            .child(icon(CHEVRON_DOWN).size(px(12.0)).text_color(pill_color)),
                    ),
            )
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.tasks.status_open = *open;
                cx.notify();
            }));
        for status in MOVABLE {
            let path = path.clone();
            status_menu =
                status_menu.item(MenuItem::new(status.label()).checked(task.status == status).on_select(
                    cx.listener(move |this, _, window, cx| this.move_task(path.clone(), status, window, cx)),
                ));
        }
        let branch = task.branch.clone();
        let mut more = DropdownMenu::new("task-more", self.tasks.more_open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(180.0))
            .trigger(crate::shell::pages::onboarding::probed(
                "task-more",
                Button::new("task-more-trigger", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .icon_only()
                    .leading(icon(ELLIPSIS).size(px(14.0)).text_color(theme.foreground)),
            ))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.tasks.more_open = *open;
                cx.notify();
            }));
        if let Some(branch) = branch.clone() {
            more = more.item(MenuItem::new(if self.tasks.copied { "Copied" } else { "Copy branch" }).on_select(
                cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(branch.clone()));
                    this.tasks.copied = true;
                    this.tasks.more_open = false;
                    cx.notify();
                }),
            ));
        }
        if started && !task.legacy {
            let path = path.clone();
            more = more.item(
                MenuItem::new("Archive")
                    .on_select(cx.listener(move |this, _, window, cx| this.archive_task(path.clone(), window, cx))),
            );
        }
        {
            let path = path.clone();
            more = more.item(
                MenuItem::new("Discard task…")
                    .on_select(cx.listener(move |this, _, _, cx| this.open_discard(path.clone(), cx))),
            );
        }
        let active = !matches!(task.status, TaskStatus::Done | TaskStatus::Discarded) && !task.archived;
        let buttons = div()
            .flex()
            .items_center()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("th-button-", &bounds))
            .when(active && task.status == TaskStatus::Doing && started && has_changes && turn_over, |this| {
                let path = path.clone();
                this.child(
                    Button::new("task-to-review", "Move to review")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.move_task(path.clone(), TaskStatus::Review, window, cx)
                        })),
                )
            })
            .when(task.archived, |this| {
                let path = path.clone();
                this.child(crate::shell::pages::onboarding::probed(
                    "task-unarchive",
                    Button::new("task-unarchive", "Unarchive")
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, window, cx| this.unarchive_task(path.clone(), window, cx))),
                ))
            })
            .when(active && !started, |this| {
                let path = path.clone();
                this.child(
                    Button::new("task-start", "Start")
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, window, cx| this.start_task(path.clone(), window, cx))),
                )
            })
            .when_some(task.pr.filter(|_| started || task.status == TaskStatus::Done), |this, number| {
                let shown = self.tasks.prs.get(&path);
                let label = shown.map(|pr| pr.short()).unwrap_or_else(|| format!("PR #{number}"));
                let tip = shown.map(|pr| format!("{} · open on GitHub", pr.summary())).unwrap_or_else(|| "Open on GitHub".into());
                let url = shown.map(|pr| pr.url.clone()).filter(|url| !url.is_empty());
                let button = Button::new("task-pr", label).variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(
                    cx.listener(move |_, _, _, cx| {
                        // Click checks open no browser.
                        let checking = cfg!(feature = "screenshot") && std::env::var_os("LOOMFOX_SCREENSHOT").is_some();
                        if let Some(url) = url.as_ref().filter(|_| !checking) {
                            cx.open_url(url);
                        }
                    }),
                );
                this.child(crate::shell::pages::onboarding::probed(
                    "task-pr",
                    crate::ui::tooltip::Tooltip::new("task-pr-tip", tip).trigger(button),
                ))
            })
            .when(active && started && task.pr.is_none() && task.branch.is_some(), |this| {
                let path = path.clone();
                let busy = self.tasks.pr_busy.as_ref() == Some(&path);
                this.child(crate::shell::pages::onboarding::probed(
                    "task-open-pr",
                    Button::new("task-open-pr", if busy { "Opening…" } else { "Open pull request" })
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_pull_request(path.clone(), cx))),
                ))
            })
            // A task whose work is on GitHub is reviewed and merged there, from its PR button.
            .when(active && started && !task.merges_on_github, |this| {
                let (review, merge) = (path.clone(), path.clone());
                this.child(
                    Button::new("task-review", "Review changes")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.review_changes(review.clone(), window, cx)),
                        ),
                )
                .child(
                    Button::new("task-merge", "Merge…")
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, window, cx| this.open_merge(merge.clone(), window, cx))),
                )
            })
            .when(active, |this| this.child(more));
        let who = row.fox.as_deref().map(|fox| foxes::display(profile, fox));
        let mono = self.mono.clone();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .h(px(52.0))
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(task.title.clone()),
                            )
                            .child(status_menu)
                            .when_some(who.clone(), |this, name| {
                                let fox = row.fox.clone().unwrap_or_default();
                                this.child(
                                    div()
                                        .id("task-fox")
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .cursor_pointer()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .hover(|style| style.text_color(brand::apricot()))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_profile(fox.clone(), window, cx)
                                        }))
                                        .child(fox_badge(&name, profile.and_then(|p| p.portrait.as_ref()), 18.0))
                                        .child(name),
                                )
                            })
                            .when_some(branch, |this, branch| {
                                this.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .min_w_0()
                                        .child(icon(GIT_BRANCH).size(px(13.0)).text_color(theme.muted_foreground))
                                        .child(
                                            div()
                                                .truncate()
                                                .font_family(mono)
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(branch),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(git_line(self, row)),
                            ),
                    )
                    .child(buttons),
            )
            .when_some(self.tasks.error.clone(), |this, error| {
                this.child(div().px_4().pb_2().child(error_box(error, theme)))
            })
    }

    // Dialogs.

    /// New project's choices, fields and buttons: in the dialog, and inline in a company with no
    /// projects (`inline`: no Cancel).
    /// The add-project dialogs' body and footer: Clone from URL (the URL, the name it gives, the
    /// hooks box), Create new project (a name, git repository or plain folder), or, after Browse
    /// folder… failed, why.
    pub(in crate::shell) fn new_project_form(&self, theme: &Theme, cx: &mut Context<Self>) -> (Div, Div) {
        let form = &self.tasks.new_project;
        let field = |label: &'static str, input: AnyElement| {
            div().flex_1().min_w_0().flex().flex_col().gap_2().child(Label::new(label)).child(input)
        };
        let hooks = Checkbox::new("np-trust-hooks", form.trust_hooks)
            .label("Run this repository's own git hooks and filters")
            .description("Leave this off for code you don't know. Git still works; tasks just skip the repository's hooks and filters.")
            .on_toggle({
                let this = cx.entity().downgrade();
                move |on, _, cx| {
                    let on = *on;
                    let _ = this.update(cx, |this, cx| {
                        this.tasks.new_project.trust_hooks = on;
                        cx.notify();
                    });
                }
            });
        let hooks = div()
            .on_children_prepainted(|bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record("np-trust-hooks", *bounds);
                }
            })
            .child(hooks);
        let named = self.sourced_project_name(cx).map(|name| {
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!("Named {name}. Rename it any time from the project menu."))
        });
        let kinds = [(SourceChoice::NewRepo, "Git repository"), (SourceChoice::Plain, "Plain folder")];
        let kind_choice = div()
            .flex()
            .p(px(3.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("np-kind-", &bounds))
            .children(kinds.into_iter().enumerate().map(|(ix, (choice, label))| {
                let on = form.source == choice;
                div()
                    .id(("np-kind", ix))
                    .flex_1()
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .text_sm()
                    .cursor_pointer()
                    .when(on, |this| this.bg(brand::panel_raised()).font_weight(FontWeight::MEDIUM))
                    .when(!on, |this| this.text_color(theme.muted_foreground))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let form = &mut this.tasks.new_project;
                        form.source = choice;
                        form.kind = if choice == SourceChoice::Plain { ProjectKind::Folder } else { ProjectKind::Code };
                        cx.notify();
                    }))
                    .child(label)
            }));
        let kind_hint = if form.source == SourceChoice::Plain {
            "Files without git: notes, research, designs."
        } else {
            "An empty git repository with a README, in your Loomfox folder."
        };
        let fields: AnyElement = match form.source {
            SourceChoice::Clone => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(field("Repository URL", form.url.clone().into_any_element()))
                .children(named)
                .child(hooks)
                .into_any_element(),
            SourceChoice::NewRepo | SourceChoice::Plain => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(field("Name", form.name.clone().into_any_element()))
                .child(kind_choice)
                .child(div().text_xs().text_color(theme.muted_foreground).child(kind_hint))
                .into_any_element(),
            SourceChoice::Existing => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(match &form.folder {
                    Some(folder) => format!("Loomfox couldn't add {}.", crate::shell::display_path(folder)),
                    None => "Loomfox couldn't add that folder.".into(),
                })
                .into_any_element(),
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("np-section-", &bounds))
            .child(fields)
            .when_some(form.progress.clone().filter(|_| form.busy), |this, line| {
                this.child(
                    div()
                        .truncate()
                        .font_family(self.mono.clone())
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(line),
                )
            })
            .when_some(form.error.clone(), |this, error| this.child(error_box(error, theme)));
        let existing = form.source == SourceChoice::Existing;
        let label = match (form.busy, form.source) {
            (true, SourceChoice::Clone) => "Cloning…",
            (true, _) => "Creating…",
            (false, SourceChoice::Clone) => "Clone",
            (false, _) => "Create project",
        };
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("np-footer-", &bounds))
            .child(Button::new("np-cancel", if existing { "Close" } else { "Cancel" }).variant(ButtonVariant::Outline).on_click(
                cx.listener(|this, _, _, cx| {
                    this.tasks.new_project.open = false;
                    cx.notify();
                }),
            ))
            .when(!existing, |this| {
                this.child(crate::shell::pages::onboarding::pill_button(
                    "np-create",
                    label.into(),
                    false,
                    cx.listener(|this, _, window, cx| {
                        if !this.tasks.new_project.busy {
                            this.create_project(window, cx);
                        }
                    }),
                ))
            });
        (body, footer)
    }

    pub(in crate::shell) fn new_project_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.tasks.new_project;
        let (body, footer) = self.new_project_form(theme, cx);
        let company = self.company_view().map(|c| c.name.clone()).unwrap_or_default();
        let (title, line, focus) = match form.source {
            SourceChoice::Clone => (
                "Clone from URL",
                format!("A copy of a repository, as a project in {company}. GitHub, GitLab and Bitbucket links all work."),
                form.url.read(cx).focus_handle(cx),
            ),
            SourceChoice::Existing => ("Add folder", String::new(), form.name.read(cx).focus_handle(cx)),
            SourceChoice::NewRepo | SourceChoice::Plain => (
                "Create new project",
                format!("An empty project in {company}'s folder."),
                form.name.read(cx).focus_handle(cx),
            ),
        };
        Dialog::new("new-project", form.open)
            .width(px(480.0))
            .initial_focus(focus)
            .title(title)
            .description(line)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.tasks.new_project.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }

    pub(in crate::shell) fn merge_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.tasks.merge;
        let row = self.company_view().and_then(|company| company.rows.iter().find(|row| row.path == form.path));
        let title = row.and_then(|row| row.task.as_ref()).map(|task| task.title.clone()).unwrap_or_default();
        let base = row
            .and_then(|row| row.task.as_ref())
            .and_then(|task| task.base.as_deref())
            .map(|base| task::merge_target(base).to_string())
            .unwrap_or_else(|| "main".into());
        let mono = self.mono.clone();
        let list = |items: &[String], empty: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .max_h(px(140.0))
                .overflow_hidden()
                .font_family(mono.clone())
                .text_xs()
                .when(items.is_empty(), |this| this.text_color(theme.muted_foreground).child(empty))
                .children(items.iter().take(12).map(|item| div().truncate().child(item.clone())))
                .when(items.len() > 12, |this| {
                    this.child(div().text_color(theme.muted_foreground).child(format!("and {} more", items.len() - 12)))
                })
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Label::new("Commits"))
                    .child(list(&form.commits, "No commits yet")),
            )
            .child(
                div().flex().flex_col().gap_2().child(Label::new("Files")).child(list(&form.files, "No changed files")),
            )
            .when(!form.dirty.is_empty(), |this| {
                this.child(
                    Checkbox::new("merge-commit-all", form.commit_all)
                        .label(format!("Commit all ({} uncommitted)", form.dirty.len()))
                        .description(format!("Commits them first with the message \"{title}\"."))
                        .on_toggle({
                            let this = cx.entity().downgrade();
                            move |on, _, cx| {
                                let on = *on;
                                let _ = this.update(cx, |this, cx| {
                                    this.tasks.merge.commit_all = on;
                                    cx.notify();
                                });
                            }
                        }),
                )
            })
            .when_some(form.error.clone(), |this, error| this.child(error_box(error, theme)));
        let blocked = form.busy || (!form.dirty.is_empty() && !form.commit_all);
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("merge-footer-", &bounds))
            .child(Button::new("merge-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.tasks.merge.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("merge-confirm", if form.busy { "Merging…" } else { "Merge" })
                    .disabled(blocked)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_merge(window, cx))),
            );
        Dialog::new("merge-task", form.open)
            .width(px(520.0))
            .title(format!("Merge into {base}"))
            .description(format!("\"{title}\" joins {base}; its folder and branch are removed."))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.tasks.merge.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }

    pub(in crate::shell) fn discard_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.tasks.discard;
        let row = self.company_view().and_then(|company| company.rows.iter().find(|row| row.path == form.path));
        let task = row.and_then(|row| row.task.as_ref());
        let title = task.map(|task| task.title.clone()).unwrap_or_default();
        let what = match task.and_then(|task| task.branch.clone()).filter(|_| row.is_some_and(|row| row.exists)) {
            Some(branch) => format!("Its folder and the branch {branch} are deleted. To keep the branch, archive it instead."),
            None => "It moves out of the list; nothing else changes.".into(),
        };
        let forcing = !form.dirty.is_empty() || form.unmerged.is_some();
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_sm().text_color(theme.muted_foreground).child(what))
            .when_some(form.unmerged.clone(), |this, (branch, commits)| {
                let s = if commits == 1 { "" } else { "s" };
                // A plain div wraps; a Label keeps to one line.
                this.child(div().text_sm().font_weight(FontWeight::MEDIUM).child(format!(
                    "{branch} has {commits} commit{s} its base doesn't. Discard anyway deletes {} too (git branch -D).",
                    if commits == 1 { "it" } else { "them" }
                )))
            })
            .when(!form.dirty.is_empty(), |this| {
                this.child(Label::new(format!("{} uncommitted, lost too:", form.dirty.len()))).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .font_family(self.mono.clone())
                        .text_xs()
                        .children(form.dirty.iter().take(12).map(|file| div().truncate().child(file.clone()))),
                )
            })
            .when_some(form.error.clone(), |this, error| this.child(error_box(error, theme)));
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("discard-footer-", &bounds))
            .child(Button::new("discard-cancel", "Keep it").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.tasks.discard.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("discard-confirm", if forcing { "Discard anyway" } else { "Discard" })
                    .variant(ButtonVariant::Destructive)
                    .disabled(form.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_discard(window, cx))),
            );
        Dialog::new("discard-task", form.open)
            .width(px(480.0))
            .title(format!("Discard \"{title}\"?"))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.tasks.discard.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }
}

/// The core task a row stands for, as far as diff and merge preview need it.
/// The repository's name in a clone URL: "https://github.com/acme/site.git" and
/// "git@github.com:acme/site" → "site".
fn repo_name(url: &str) -> Option<String> {
    let last = url.trim().trim_end_matches('/').rsplit(['/', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty() && !name.contains(' ')).then(|| name.to_string())
}

fn task_of(row: &WorktreeRow, info: &TaskRow) -> task::Task {
    task::Task {
        key: info.key.clone(),
        n: info.n,
        id: info.id.clone(),
        goal: info.goal,
        parent: info.parent.clone(),
        deps: info.deps.clone(),
        labels: Vec::new(),
        reviewer: None,
        by: None,
        started_at: None,
        blocked: info.blocked.clone(),
        stem: String::new(),
        title: info.title.clone(),
        status: info.status,
        fox: row.fox.clone(),
        agent: info.agent.clone(),
        base: info.base.clone(),
        branch: info.branch.clone(),
        created: String::new(),
        updated: String::new(),
        merged_commit: None,
        pr: info.pr,
        merges_on_github: info.merges_on_github,
        body: info.body.clone(),
        dir: row.path.clone(),
        file: None,
        legacy: info.legacy,
        archived: info.archived,
    }
}

/// `spec` with the task as its first prompt, for agents that take one as an argument.
pub(in crate::shell) fn with_prompt(mut spec: AgentSpec, title: &str, body: &str) -> AgentSpec {
    if loomfox_agents::catalog::takes_prompt(&spec.id) {
        let prompt = if body.trim().is_empty() { title.to_string() } else { format!("{title}\n\n{}", body.trim()) };
        spec.args.push(prompt);
    }
    spec
}

#[cfg(test)]
mod tests {
    use super::repo_name;

    #[test]
    fn a_clone_is_named_for_its_repository() {
        assert_eq!(repo_name("https://github.com/acme/site.git").as_deref(), Some("site"));
        assert_eq!(repo_name("https://gitlab.com/acme/tools/").as_deref(), Some("tools"));
        assert_eq!(repo_name("git@github.com:acme/site").as_deref(), Some("site"));
        assert_eq!(repo_name("").as_deref(), None);
    }
}

/// A worktree Loomfox didn't make as a task: work from before tasks, or a worker's own checkout.
pub(in crate::shell) fn made_outside(row: &WorktreeRow) -> bool {
    match &row.task {
        Some(task) => task.legacy,
        None => row.fox.is_some(),
    }
}

/// A project header being dragged to a new place.
#[derive(Clone)]
pub(in crate::shell) struct DraggedProject {
    project: usize,
    name: String,
}

impl Render for DraggedProject {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(6.0))
            .bg(brand::panel_raised())
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.name.clone())
    }
}
