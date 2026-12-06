//! The sidebar's Projects section, after Orca's: the header ("Projects ⌄" with Activity, view
//! options, Add project and New task), the order and filters projects and tasks are shown in,
//! each project's menu (Rename, Reveal in Finder, Open in an editor, Copy path, Move up/down,
//! Hide, Remove), the Hidden projects list, and the Rename and Remove dialogs.

use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, Entity, Focusable, FontWeight, PathPromptOptions, Window, div, prelude::*, px};
use loomfox_core::project::{self, ProjectKind};

use super::Shell;
use super::tasks::{SourceChoice, error_box, icon_button};
use crate::brand;
use crate::data::{self, ProjectView};
use crate::icons::{
    BELL, CHEVRON_DOWN, CHEVRON_RIGHT, ELLIPSIS, EYE_OFF, FOLDER, FOLDER_OPEN, FOLDER_PLUS, GLOBE, LAYERS, PALETTE, PLUS, SHIELD,
    SLIDERS_HORIZONTAL, TRASH_2, icon,
};
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dialog::Dialog;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem, Submenu};
use crate::ui::input::TextInput;
use crate::ui::label::Label;
use crate::ui::popover::{Align, Side};
use crate::ui::tooltip::Tooltip;
use crate::ui_state::{CompanyUi, GroupBy, ProjectOrder, UiState, ViewOptions};

/// Editors "Open in" looks for, first found wins.
const EDITORS: [&str; 4] = ["Cursor", "Visual Studio Code", "Zed", "Windsurf"];

pub(super) struct RenameForm {
    pub open: bool,
    pub project: usize,
    pub name: Entity<TextInput>,
    pub error: Option<String>,
}

pub(super) struct RemoveForm {
    pub open: bool,
    pub project: usize,
    /// Also move the project's folder to the Trash (projects Loomfox made only).
    pub trash: bool,
    pub busy: bool,
    pub error: Option<String>,
}

/// Allow repository hooks…: the confirm for project `project`.
pub(super) struct AllowHooksForm {
    pub open: bool,
    pub project: usize,
    pub error: Option<String>,
}

pub(super) struct ProjectsUi {
    pub state: UiState,
    /// The view options menu, the Add project menu, and the project whose menu is open.
    pub options_open: bool,
    pub add_open: bool,
    pub menu: Option<usize>,
    pub rename: RenameForm,
    pub remove: RemoveForm,
    pub allow_hooks: AllowHooksForm,
    /// The group whose name is being edited in the sidebar, and its field.
    pub group_edit: Option<usize>,
    pub group_name: Entity<TextInput>,
    /// The first editor found, for "Open in".
    // Read by Project settings' Open in, which replaces the menu's item.
    #[allow(dead_code)]
    pub editor: Option<&'static str>,
}

impl ProjectsUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            state: UiState::load(),
            options_open: false,
            add_open: false,
            menu: None,
            rename: RenameForm {
                open: false,
                project: 0,
                name: cx.new(|cx| TextInput::new(cx).placeholder("Project name")),
                error: None,
            },
            remove: RemoveForm { open: false, project: 0, trash: false, busy: false, error: None },
            allow_hooks: AllowHooksForm { open: false, project: 0, error: None },
            group_edit: None,
            group_name: cx.new(|cx| TextInput::new(cx).bare().placeholder("Group name")),
            editor: EDITORS.into_iter().find(|name| Path::new("/Applications").join(format!("{name}.app")).exists()),
        }
    }
}

/// `projects` in the order the sidebar shows them: by the user's manual order (ids it doesn't
/// know follow in folder order), or by latest task activity, newest first.
pub(super) fn ordered(projects: &[ProjectView], company: &crate::data::CompanyView, ui: &CompanyUi) -> Vec<usize> {
    let mut ixs: Vec<usize> = (0..projects.len()).collect();
    let manual = |ix: &usize| ui.order.iter().position(|id| *id == projects[*ix].id).unwrap_or(usize::MAX);
    ixs.sort_by_key(manual);
    if ui.view.project_order == ProjectOrder::Name {
        ixs.sort_by_key(|ix| projects[*ix].name.to_lowercase());
    }
    if ui.view.project_order == ProjectOrder::Recent {
        let latest = |ix: usize| {
            company
                .rows
                .iter()
                .filter(|row| row.project == ix)
                .filter_map(|row| row.task.as_ref().map(|task| task.updated.clone()))
                .max()
                .unwrap_or_default()
        };
        // Stable: projects with equal activity keep the manual order.
        ixs.sort_by_key(|ix| std::cmp::Reverse(latest(*ix)));
    }
    ixs
}

impl Shell {
    fn company_key(&self) -> Option<String> {
        self.current_company().map(|company| company.path.to_string_lossy().to_string())
    }

    /// How the current company is shown.
    pub(super) fn company_ui(&self) -> CompanyUi {
        self.company_key().and_then(|key| self.projects.state.companies.get(&key).cloned()).unwrap_or_default()
    }

    pub(super) fn view_options(&self) -> ViewOptions {
        self.company_ui().view
    }

    /// Changes how the current company is shown, and remembers it.
    pub(super) fn update_company_ui(&mut self, change: impl FnOnce(&mut CompanyUi), cx: &mut Context<Self>) {
        let Some(key) = self.company_key() else { return };
        change(self.projects.state.companies.entry(key).or_default());
        self.projects.state.save();
        cx.notify();
    }

    /// The projects listed in the sidebar, in order: not hidden, and in the project filter.
    pub(super) fn listed_projects(&self) -> Vec<usize> {
        let Some(company) = self.current_company() else { return Vec::new() };
        let ui = self.company_ui();
        ordered(&company.projects, company, &ui)
            .into_iter()
            .filter(|ix| {
                let project = &company.projects[*ix];
                !project.hidden && (ui.view.projects.is_empty() || ui.view.projects.contains(&project.id))
            })
            .collect()
    }

    /// "Projects ⌄" and its actions. The title and chevron fold the section.
    pub(super) fn projects_header(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.company_ui();
        let collapsed = ui.projects_collapsed;
        let filters = ui.view.filters();
        let unread = self.activity_unread();
        let fold = div()
            .on_children_prepainted(|bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record("hdr-fold", *bounds);
                }
            })
            .flex_1()
            .min_w_0()
            .child(
                Tooltip::new("projects-fold-tip", if collapsed { "Expand Projects" } else { "Collapse Projects" })
                    .trigger(
                        div()
                            .id("projects-fold")
                            .group("projects-fold")
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_company_ui(|ui| ui.projects_collapsed = !ui.projects_collapsed, cx)
                            }))
                            .child(
                                div()
                                    .pl_2()
                                    .truncate()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child("Projects"),
                            )
                            .child(
                                div()
                                    .size(px(20.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.0))
                                    .group_hover("projects-fold", |style| style.bg(brand::panel_raised()))
                                    .child(icon(CHEVRON_DOWN).size(px(14.0)).text_color(theme.muted_foreground).when(
                                        collapsed,
                                        |icon| {
                                            icon.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                                -std::f32::consts::FRAC_PI_2,
                                            )))
                                        },
                                    )),
                            ),
                    ),
            );
        let bell = div()
            .id("activity-trigger")
            .on_click(cx.listener(|this, _, window, cx| this.toggle_activity(window, cx)))
            .child(dot_button("activity-button", "hdr-activity", BELL, "View activity".into(), unread > 0, theme));
        let options_tip = match filters {
            0 => "View options".to_string(),
            1 => "View options (1 filter)".to_string(),
            n => format!("View options ({n} filters)"),
        };
        let options = self.view_options_menu(
            dot_button("options-button", "hdr-options", SLIDERS_HORIZONTAL, options_tip, filters > 0, theme),
            &ui.view,
            cx,
        );
        let add = self.add_project_menu(theme, cx);
        let new_task = div()
            .id("header-new-task")
            .on_click(cx.listener(|this, _, window, cx| {
                let project = this.new_task_project();
                if let Some(project) = project {
                    this.open_new_task(project, window, cx);
                } else {
                    this.open_new_project(window, cx);
                }
            }))
            .child(icon_button("header-new-task-button", "hdr-newtask".into(), PLUS, "New task".into(), theme));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .mt_1()
            .h(px(32.0))
            .child(fold)
            .child(
                div().flex().flex_none().items_center().gap_1().child(bell).child(options).child(add).child(new_task),
            )
            .into_any_element()
    }

    /// Where the header's New task goes: the selected row's project, else the first listed code
    /// project.
    pub(super) fn new_task_project(&self) -> Option<usize> {
        let company = self.current_company()?;
        let selected = self.selected_row().map(|row| row.project);
        selected.or_else(|| self.listed_projects().into_iter().find(|ix| company.projects[*ix].repo.is_some()))
    }

    fn view_options_menu(&self, trigger: AnyElement, view: &ViewOptions, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else { return trigger };
        let mut menu = DropdownMenu::new("view-options", self.projects.options_open)
            .side(Side::Bottom)
            .align(Align::Start)
            .width(px(288.0))
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.projects.options_open = *open;
                cx.notify();
            }));
        if !view.projects.is_empty() {
            menu =
                menu.item(MenuItem::new("Clear project filter").on_select(
                    cx.listener(|this, _, _, cx| this.update_company_ui(|ui| ui.view.projects.clear(), cx)),
                ))
                .separator();
        }
        // Show: which projects, and whose tasks.
        let shown = match view.projects.len() {
            0 => "All projects".to_string(),
            1 => company
                .projects
                .iter()
                .find(|project| project.id == view.projects[0])
                .map(|project| project.name.clone())
                .unwrap_or_else(|| "1 project".into()),
            n => format!("{n} projects"),
        };
        let mut projects = Submenu::new(format!("Projects · {shown}")).width(px(220.0));
        for project in company.projects.iter().filter(|project| !project.hidden) {
            let id = project.id.clone();
            let picked = view.projects.contains(&id);
            projects =
                projects.item(MenuItem::new(project.name.clone()).checked(picked).close_on_select(false).on_select(
                    cx.listener(move |this, _, _, cx| {
                        let id = id.clone();
                        this.update_company_ui(
                            move |ui| {
                                if !ui.view.projects.contains(&id) {
                                    ui.view.projects.push(id);
                                } else {
                                    ui.view.projects.retain(|other| *other != id);
                                }
                            },
                            cx,
                        )
                    }),
                ));
        }
        let name = |fox: &str| if fox == loomfox_core::fox::GOD { "You".to_string() } else { company.fox_name(fox) };
        let fox_label = view.fox.as_deref().map(name).unwrap_or_else(|| "All workers".into());
        let mut foxes = Submenu::new(format!("Tasks for · {fox_label}")).width(px(200.0));
        let mut choices: Vec<Option<String>> = vec![None];
        choices.push(Some(loomfox_core::fox::GOD.to_string()));
        choices.extend(company.foxes.iter().cloned().map(Some));
        for fox in choices {
            let label = fox.as_deref().map(name).unwrap_or_else(|| "All workers".into());
            let picked = view.fox == fox;
            foxes = foxes.item(MenuItem::new(label).radio(picked).on_select(cx.listener(move |this, _, _, cx| {
                let fox = fox.clone();
                this.update_company_ui(move |ui| ui.view.fox = fox, cx)
            })));
        }
        menu = menu.label("Show").submenu(projects).submenu(foxes).separator().label("Group by");
        for group in GroupBy::ALL {
            menu = menu.item(MenuItem::new(group.label()).radio(view.group == group).on_select(
                cx.listener(move |this, _, _, cx| this.update_company_ui(move |ui| ui.view.group = group, cx)),
            ));
        }
        let mut order = Submenu::new(format!("Project order · {}", view.project_order.label())).width(px(260.0));
        for choice in ProjectOrder::ALL {
            order = order.item(
                MenuItem::new(format!("{} — {}", choice.label(), choice.description()))
                    .radio(view.project_order == choice)
                    .on_select(cx.listener(move |this, _, _, cx| {
                        this.update_company_ui(move |ui| ui.view.project_order = choice, cx)
                    })),
            );
        }
        menu.separator()
            .submenu(order)
            .separator()
            .label("Filters")
            .item(MenuItem::new("Show done tasks").checked(view.show_done).close_on_select(false).on_select(
                cx.listener(|this, _, _, cx| this.update_company_ui(|ui| ui.view.show_done = !ui.view.show_done, cx)),
            ))
            .item(
                MenuItem::new("Hide work from before tasks")
                    .checked(view.hide_legacy)
                    .close_on_select(false)
                    .on_select(cx.listener(|this, _, _, cx| {
                        this.update_company_ui(|ui| ui.view.hide_legacy = !ui.view.hide_legacy, cx)
                    })),
            )
            .into_any_element()
    }

    /// Folder-plus: Browse folder…, Clone from URL…, Create new project….
    fn add_project_menu(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        DropdownMenu::new("add-project", self.projects.add_open)
            .side(Side::Bottom)
            .align(Align::Start)
            .width(px(220.0))
            .trigger(icon_button(
                "add-project-button",
                "hdr-addproject".into(),
                FOLDER_PLUS,
                "Add project".into(),
                theme,
            ))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.projects.add_open = *open;
                cx.notify();
            }))
            .label("Add project")
            .item(MenuItem::new("Browse folder…").icon_svg(FOLDER_OPEN).on_select(cx.listener(
                |this, _, window, cx| {
                    this.projects.add_open = false;
                    this.browse_for_project(window, cx);
                },
            )))
            .item(MenuItem::new("Clone from URL…").icon_svg(GLOBE).on_select(cx.listener(|this, _, window, cx| {
                this.projects.add_open = false;
                this.open_clone_project(window, cx);
            })))
            .item(MenuItem::new("Create new project…").icon_svg(PLUS).on_select(cx.listener(|this, _, window, cx| {
                this.projects.add_open = false;
                this.open_new_project(window, cx);
            })))
            .into_any_element()
    }

    /// The folder picker; the picked folder becomes a project at once (see `add_existing_folder`).
    pub(super) fn browse_for_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "screenshot")]
        if let Some(path) = std::env::var_os("LOOMFOX_SCREENSHOT_PICK_FOLDER") {
            self.add_existing_folder(PathBuf::from(path), window, cx);
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add Project".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| this.add_existing_folder(path, window, cx));
        })
        .detach();
    }

    /// Browse folder…'s folder becomes a project at once, named for it (with " 2"… when the
    /// name is taken): a repository as code, anything else as a folder. One that already is a
    /// project is opened instead. Repository hooks stay off until allowed from the project menu.
    pub(super) fn add_existing_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
        let taken = self.current_company().and_then(|company| {
            company.projects.iter().find(|project| {
                project.external.as_ref().and_then(|dir| dir.canonicalize().ok()).as_ref() == Some(&canonical)
            })
        });
        if let Some(folder) = taken.and_then(|project| project.external.clone()) {
            let row = self.row_path(&folder).unwrap_or(folder);
            self.select_worktree(Some(row), window, cx);
            return;
        }
        let form = &mut self.tasks.new_project;
        form.open = false;
        form.source = SourceChoice::Existing;
        form.kind = if path.join(".git").exists() { ProjectKind::Code } else { ProjectKind::Folder };
        form.folder = Some(path);
        form.trust_hooks = false;
        form.error = None;
        form.progress = None;
        self.create_project(window, cx);
    }

    /// A project's menu: on its header's "⋯", or a right-click on the header.
    pub(super) fn project_menu(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let open = self.projects.menu == Some(ix);
        let trigger = div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(format!("hdr-projectmenu-{ix}"), *bounds);
                }
            })
            .child(
                div()
                    .id(("project-menu-trigger", ix))
                    .size(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(brand::panel_raised()))
                    .when(!open, |this| this.invisible().group_hover(format!("project-header-{ix}"), |s| s.visible()))
                    .child(icon(ELLIPSIS).size(px(14.0)).text_color(theme.muted_foreground)),
            );
        let Some(company) = self.current_company() else { return trigger.into_any_element() };
        let Some(project) = company.projects.get(ix) else { return trigger.into_any_element() };
        let id = project.id.clone();
        let ui = self.company_ui();
        let hiding_outside = ui.hide_outside.contains(&id);
        let has_outside = self.has_outside_worktrees(ix);
        let groups: Vec<String> = ui.groups.iter().map(|group| group.name.clone()).collect();
        let in_group = ui.group_of(&id);
        let close = |this: &mut Shell| this.projects.menu = None;
        // Anchored at the "⋯" with its left edge, opening down.
        let mut menu = DropdownMenu::new(("project-menu", ix), open)
            .side(Side::Bottom)
            .align(Align::Start)
            // Wide enough that no item wraps ("Hide worktrees made outside Loomfox").
            .width(px(340.0))
            .trigger(trigger)
            .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                this.projects.menu = open.then_some(ix);
                cx.notify();
            }))
            .item(MenuItem::new("Project settings").icon_svg(SLIDERS_HORIZONTAL).on_select(cx.listener(
                move |this, _, window, cx| {
                    close(this);
                    this.open_project_settings(ix, false, window, cx);
                },
            )))
            .item(MenuItem::new("Change project icon").icon_svg(PALETTE).on_select(cx.listener(
                move |this, _, window, cx| {
                    close(this);
                    this.open_project_settings(ix, true, window, cx);
                },
            )))
            .item(
                MenuItem::new("Hide worktrees made outside Loomfox")
                    .icon_svg(EYE_OFF)
                    .checked(hiding_outside)
                    .disabled(!has_outside && !hiding_outside)
                    .on_select(cx.listener({
                        let id = id.clone();
                        move |this, _, _, cx| {
                            close(this);
                            let id = id.clone();
                            this.update_company_ui(
                                move |ui| {
                                    if !ui.hide_outside.remove(&id) {
                                        ui.hide_outside.insert(id);
                                    }
                                },
                                cx,
                            );
                        }
                    })),
            )
            .item(MenuItem::new("New group from project").icon_svg(LAYERS).on_select(cx.listener({
                let (id, name) = (id.clone(), project.name.clone());
                move |this, _, window, cx| {
                    close(this);
                    // Named after the project, its name selected to keep with Return or type over.
                    let (id, name) = (id.clone(), name.clone());
                    let at = std::rc::Rc::new(std::cell::Cell::new(0));
                    let made = at.clone();
                    this.update_company_ui(move |ui| made.set(ui.new_group_from(&id, &name)), cx);
                    this.start_group_edit(at.get(), window, cx);
                }
            })));
        let mut move_to = Submenu::new("Move to group").icon_svg(FOLDER);
        for (group_ix, name) in groups.iter().enumerate() {
            let id = id.clone();
            move_to = move_to.item(MenuItem::new(name.clone()).radio(in_group == Some(group_ix)).on_select(cx.listener(
                move |this, _, _, cx| {
                    close(this);
                    let id = id.clone();
                    this.update_company_ui(move |ui| ui.move_to_group(&id, Some(group_ix)), cx);
                },
            )));
        }
        move_to = move_to.item(MenuItem::new("No group").radio(in_group.is_none()).on_select(cx.listener({
            let id = id.clone();
            move |this, _, _, cx| {
                close(this);
                let id = id.clone();
                this.update_company_ui(move |ui| ui.move_to_group(&id, None), cx);
            }
        })));
        menu = menu.submenu(move_to).separator();
        // Until Project settings has its trust section, untrusted projects keep this here.
        if project.hooks_off {
            menu = menu.item(MenuItem::new("Allow repository hooks…").icon_svg(SHIELD).on_select(cx.listener(
                move |this, _, _, cx| {
                    close(this);
                    this.projects.allow_hooks = AllowHooksForm { open: true, project: ix, error: None };
                    cx.notify();
                },
            )));
        }
        menu.item(MenuItem::new("Hide from sidebar").icon_svg(EYE_OFF).on_select(cx.listener(move |this, _, _, cx| {
            close(this);
            this.set_project_hidden(ix, true, cx);
        })))
        .item(MenuItem::new("Remove project").icon_svg(TRASH_2).destructive(true).on_select(cx.listener(
            move |this, _, window, cx| {
                close(this);
                this.open_remove_project(ix, window, cx);
            },
        )))
        .into_any_element()
    }

    /// Project settings (or, with `icon`, its icon). Until the settings page has a project
    /// section, this is the rename dialog.
    pub(super) fn open_project_settings(&mut self, ix: usize, _icon: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_rename_project(ix, window, cx);
    }

    /// Puts group `ix`'s name in an inline field, all of it selected.
    pub(super) fn start_group_edit(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.company_ui().groups.get(ix).map(|group| group.name.clone()) else { return };
        self.projects.group_edit = Some(ix);
        self.projects.group_name.update(cx, |input, cx| {
            input.set_text(name, window, cx);
            input.select_all(window, cx);
        });
        let handle = self.projects.group_name.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Ends the inline edit of a group's name: Return or a click away keeps it, Escape doesn't.
    pub(super) fn finish_group_edit(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(ix) = self.projects.group_edit.take() else { return };
        if keep {
            let name = self.projects.group_name.read(cx).text().to_string();
            self.update_company_ui(move |ui| ui.rename_group(ix, &name), cx);
        }
        cx.notify();
    }

    /// A group's heading: a fold chevron and its name in capitals (double-click to rename).
    pub(super) fn group_heading(
        &self,
        group: usize,
        name: &str,
        collapsed: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let probe = format!("group-{group}");
        let editing = self.projects.group_edit == Some(group);
        let chevron = icon(if collapsed { CHEVRON_RIGHT } else { CHEVRON_DOWN })
            .size(px(11.0))
            .text_color(theme.muted_foreground);
        let row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .mt_2()
            .px_2()
            .pt_1()
            .font_family(self.mono.clone())
            .text_size(px(11.0))
            .text_color(theme.muted_foreground);
        let row = if editing {
            row.child(chevron)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px_1()
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(brand::fox_orange())
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                            if event.keystroke.key == "escape" {
                                this.finish_group_edit(false, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .child(self.projects.group_name.clone()),
                )
                .into_any_element()
        } else {
            row.id(("project-group", group))
                .cursor_pointer()
                .hover(|style| style.text_color(theme.foreground))
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    // A double-click renames; its first click already folded, so unfold back.
                    let rename = event.click_count() >= 2;
                    this.update_company_ui(
                        move |ui| {
                            if let Some(group) = ui.groups.get_mut(group) {
                                group.collapsed = !group.collapsed;
                            }
                        },
                        cx,
                    );
                    if rename {
                        this.start_group_edit(group, window, cx);
                    }
                }))
                .child(chevron)
                .child(name.to_uppercase())
                .into_any_element()
        };
        div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(probe.clone(), *bounds);
                }
            })
            .child(row)
            .into_any_element()
    }

    /// A project's header dropped on another's takes its place.
    pub(super) fn drop_project_on(&mut self, dragged: usize, target: usize, cx: &mut Context<Self>) {
        let listed = self.listed_projects();
        let (Some(from), Some(to)) =
            (listed.iter().position(|ix| *ix == dragged), listed.iter().position(|ix| *ix == target))
        else {
            return;
        };
        if from != to {
            self.move_project(dragged, to as isize - from as isize, cx);
        }
    }

    /// Right-clicking a project's header opens its menu.
    pub(super) fn on_project_right_click(
        &self,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
            this.projects.menu = Some(ix);
            cx.notify();
        })
    }

    /// Moves project `ix` `by` places up (negative) or down among the listed ones, in the manual
    /// order (a header dropped on another's).
    pub(super) fn move_project(&mut self, ix: usize, by: isize, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let mut ids: Vec<String> = ordered(&company.projects, company, &self.company_ui())
            .into_iter()
            .map(|ix| company.projects[ix].id.clone())
            .collect();
        // Moving past hidden or filtered-out projects: swap with the next listed one.
        let listed: Vec<String> =
            self.listed_projects().into_iter().map(|ix| company.projects[ix].id.clone()).collect();
        let id = company.projects[ix].id.clone();
        let Some(at) = listed.iter().position(|other| *other == id) else { return };
        let Some(other) = at.checked_add_signed(by).and_then(|to| listed.get(to)).cloned() else { return };
        // Out of its place, then in at the other's: before it moving up, after it moving down.
        ids.retain(|x| *x != id);
        let Some(to) = ids.iter().position(|x| *x == other) else { return };
        ids.insert(if by > 0 { to + 1 } else { to }, id);
        self.update_company_ui(
            move |ui| {
                ui.order = ids;
                ui.view.project_order = ProjectOrder::Manual;
            },
            cx,
        );
    }

    fn set_project_hidden(&mut self, ix: usize, hidden: bool, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let (path, id) = (company.path.clone(), company.projects[ix].id.clone());
        if let Err(error) = project::set_hidden(&path, &id, hidden) {
            self.tasks.error = Some(error);
        }
        self.reload(cx);
    }

    /// Reads the Loomfox folder again now (after a change the app made).
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        let companies = data::load(self.root.clone());
        let git = data::statuses(&companies);
        self.apply(companies, git, cx);
    }

    /// "Hidden projects (N)", each with Show, under the list.
    pub(super) fn hidden_projects(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let company = self.current_company()?;
        let hidden: Vec<(usize, &ProjectView)> =
            company.projects.iter().enumerate().filter(|(_, project)| project.hidden).collect();
        if hidden.is_empty() {
            return None;
        }
        let rows = hidden.into_iter().map(|(ix, project)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .pl_2()
                .h(px(28.0))
                .rounded(px(6.0))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(div().min_w_0().truncate().child(project.name.clone()))
                .child(
                    div()
                        .on_children_prepainted(move |bounds, _, _| {
                            if let Some(bounds) = bounds.first() {
                                crate::probe::record(format!("unhide-{ix}"), *bounds);
                            }
                        })
                        .child(
                            Button::new(("unhide-project", ix), "Show")
                                .variant(ButtonVariant::Ghost)
                                .size(crate::ui::button::ButtonSize::Xs)
                                .on_click(cx.listener(move |this, _, _, cx| this.set_project_hidden(ix, false, cx))),
                        ),
                )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .mt_2()
                .child(
                    div()
                        .pl_2()
                        .h(px(28.0))
                        .flex()
                        .items_center()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(format!("Hidden projects ({})", company.projects.iter().filter(|p| p.hidden).count())),
                )
                .children(rows)
                .into_any_element(),
        )
    }

    // Rename.

    pub(super) fn open_rename_project(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.current_company().and_then(|company| company.projects.get(ix)).map(|p| p.name.clone())
        else {
            return;
        };
        let form = &mut self.projects.rename;
        form.open = true;
        form.project = ix;
        form.error = None;
        form.name.update(cx, |input, cx| input.set_text(&name, window, cx));
        let handle = form.name.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn confirm_rename(&mut self, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let form = &self.projects.rename;
        let Some(project) = company.projects.get(form.project) else { return };
        let name = form.name.read(cx).text().to_string();
        match project::set_name(&company.path, &project.id, &name) {
            Ok(_) => {
                self.projects.rename.open = false;
                self.reload(cx);
            },
            Err(error) => self.projects.rename.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn rename_project_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.projects.rename;
        let id = self
            .current_company()
            .and_then(|company| company.projects.get(form.project))
            .map(|project| project.id.clone())
            .unwrap_or_default();
        let body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Label::new("Name"))
            .child(form.name.clone())
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("Only the name changes: its folder ({id}), tasks and agents stay as they are.")),
            )
            .when_some(form.error.clone(), |this, error| this.child(error_box(error, theme)));
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("rename-footer-", &bounds))
            .child(Button::new("rename-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.projects.rename.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("rename-save", "Rename").on_click(cx.listener(|this, _, _, cx| this.confirm_rename(cx))),
            );
        Dialog::new("rename-project", form.open)
            .width(px(420.0))
            .title("Rename project")
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.projects.rename.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }

    // Remove.

    pub(super) fn open_remove_project(&mut self, ix: usize, _window: &mut Window, cx: &mut Context<Self>) {
        self.projects.remove = RemoveForm { open: true, project: ix, trash: false, busy: false, error: None };
        cx.notify();
    }

    fn confirm_remove(&mut self, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let form = &self.projects.remove;
        let Some(project) = company.projects.get(form.project).cloned() else { return };
        let trash = if form.trash && project.external.is_none() {
            match project::trash_dir() {
                // Checks never reach the user's Trash.
                Some(_) if cfg!(feature = "screenshot") && std::env::var_os("LOOMFOX_TRASH_DIR").is_none() => {
                    self.projects.remove.error = Some("Set LOOMFOX_TRASH_DIR to move files in a check build.".into());
                    cx.notify();
                    return;
                },
                Some(dir) => Some(dir),
                None => {
                    self.projects.remove.error = Some("No Trash folder: HOME isn't set.".into());
                    cx.notify();
                    return;
                },
            }
        } else {
            None
        };
        // Its tabs' programs run in its folders: end them, as merge and discard do.
        let roots: Vec<PathBuf> =
            [Some(project.path.clone()), project.external.clone()].into_iter().flatten().collect();
        let paths: Vec<PathBuf> =
            self.tab_sets.keys().filter(|path| roots.iter().any(|root| path.starts_with(root))).cloned().collect();
        match project::remove(&company.path, &project.id, trash.as_deref()) {
            Ok(_) => {
                for path in paths {
                    if let Some(set) = self.tab_sets.remove(&path) {
                        for tab in set.panes.into_values().flat_map(|pane| pane.tabs) {
                            if let Some(view) = tab.terminal() {
                                view.update(cx, |view, _| view.close());
                            }
                        }
                    }
                }
                self.projects.remove.open = false;
                self.update_company_ui(|ui| ui.order.retain(|id| *id != project.id), cx);
                self.reload(cx);
            },
            Err(error) => self.projects.remove.error = Some(error),
        }
        cx.notify();
    }

    /// The confirm behind "Allow repository hooks…" in a project's menu: the only place trust is
    /// given after a project was added.
    pub(super) fn allow_hooks_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.projects.allow_hooks;
        let project = self.current_company().and_then(|company| company.projects.get(form.project));
        let name = project.map(|project| project.name.clone()).unwrap_or_default();
        let repo = project.and_then(|project| project.repo.clone());
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(
                "Its own git hooks and filters will run when you start, commit or merge tasks, as they do \
                 when you use git yourself. Allow this only for code you trust.",
            )
            .child(div().text_xs().child("Background status never runs them, allowed or not."))
            .when_some(form.error.clone(), |this, error| this.child(error_box(error, theme)));
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("hooks-footer-", &bounds))
            .child(Button::new("hooks-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.projects.allow_hooks.open = false;
                    cx.notify();
                },
            )))
            .child(Button::new("hooks-allow", "Allow hooks").on_click(cx.listener(move |this, _, _, cx| {
                let Some(repo) = repo.clone() else { return };
                // Checks keep the user's own settings untouched: trust needs a folder of their own.
                let result = if cfg!(feature = "screenshot") && std::env::var_os("LOOMFOX_STATE_DIR").is_none() {
                    Err("Set LOOMFOX_STATE_DIR to keep trust in a check.".to_string())
                } else {
                    loomfox_core::git::trust(&repo).map(|_| ())
                };
                match result {
                    Ok(()) => this.projects.allow_hooks.open = false,
                    Err(error) => this.projects.allow_hooks.error = Some(error),
                }
                this.reload(cx);
                cx.notify();
            })));
        Dialog::new("allow-hooks", form.open)
            .width(px(480.0))
            .title(format!("Allow {name}'s repository hooks?"))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.projects.allow_hooks.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }

    pub(super) fn remove_project_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.projects.remove;
        let project = self.current_company().and_then(|company| company.projects.get(form.project));
        let name = project.map(|project| project.name.clone()).unwrap_or_default();
        let own = project.and_then(|project| project.external.clone());
        let folder = project.map(|project| project.path.clone()).unwrap_or_default();
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("remove-section-", &bounds))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Remove this project from Loomfox. Files stay on disk, so you can add it again later."),
            )
            .child(match &own {
                Some(own) => div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} is your own folder: Loomfox never moves or deletes it.",
                        super::display_path(own)
                    ))
                    .into_any_element(),
                None => Checkbox::new("remove-trash", form.trash)
                    .label("Also move files to Trash")
                    .description(format!(
                        "Moves {} with its code and task folders to the Trash.",
                        super::display_path(&folder)
                    ))
                    .on_toggle({
                        let this = cx.entity().downgrade();
                        move |on, _, cx| {
                            let on = *on;
                            let _ = this.update(cx, |this, cx| {
                                this.projects.remove.trash = on;
                                cx.notify();
                            });
                        }
                    })
                    .into_any_element(),
            })
            .when_some(form.error.clone(), |this, error| this.child(error_box(error, theme)));
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("remove-footer-", &bounds))
            .child(Button::new("remove-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.projects.remove.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("remove-confirm", if form.trash { "Remove and move to Trash" } else { "Remove" })
                    .variant(ButtonVariant::Destructive)
                    .disabled(form.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_remove(cx))),
            );
        Dialog::new("remove-project", form.open)
            .width(px(480.0))
            .title(format!("Remove {name}?"))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.projects.remove.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }
}

/// Shows `path` selected in Finder.
pub(super) fn reveal(path: &Path) {
    run_open(&["-R".as_ref(), path.as_os_str()]);
}

/// `/usr/bin/open` with `args`, not waited for.
fn run_open(args: &[&std::ffi::OsStr]) {
    if let Err(error) = std::process::Command::new("/usr/bin/open").args(args).spawn() {
        eprintln!("loomfox: could not run open: {error}");
    }
}

/// An icon button like the header's others, with a blue dot at its corner when `dot`.
fn dot_button(
    id: &'static str,
    probe: &'static str,
    glyph: &'static [u8],
    tip: String,
    dot: bool,
    theme: &Theme,
) -> AnyElement {
    div()
        .relative()
        .child(icon_button(id, probe.into(), glyph, tip, theme))
        .when(dot, |this| {
            this.child(
                div()
                    .absolute()
                    .top(px(3.0))
                    .right(px(3.0))
                    .size(px(6.0))
                    .rounded_full()
                    .bg(brand::ready())
                    .border_1()
                    .border_color(brand::panel()),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::ordered;
    use crate::data::{CompanyView, ProjectView, TaskRow, WorktreeRow};
    use crate::ui_state::{CompanyUi, ProjectOrder};

    fn project(id: &str) -> ProjectView {
        ProjectView {
            id: id.into(),
            name: id.into(),
            path: PathBuf::from(id),
            repo: None,
            external: None,
            hidden: false,
            hooks_off: false,
            icon: None,
            detached: None,
        }
    }

    fn task(project: usize, updated: &str) -> WorktreeRow {
        WorktreeRow {
            project,
            kind: loomfox_core::WorktreeKind::Linked,
            fox: None,
            label: String::new(),
            path: PathBuf::from(updated),
            exists: false,
            task: Some(TaskRow {
                key: "1".into(),
                n: Some(1),
                title: "Fix the calendar".into(),
                body: String::new(),
                status: loomfox_core::task::TaskStatus::Doing,
                agent: None,
                base: None,
                branch: None,
                ahead: None,
                legacy: false,
                updated: updated.into(),
            }),
        }
    }

    #[test]
    fn projects_follow_the_manual_order_or_recent_activity() {
        let projects = vec![project("booking"), project("research"), project("site")];
        let company = CompanyView {
            name: "Kitsune Studio".into(),
            initials: "KS".into(),
            path: PathBuf::new(),
            globe: PathBuf::new(),
            foxes: Vec::new(),
            profiles: Vec::new(),
            skills: Vec::new(),
            projects: projects.clone(),
            rows: vec![task(0, "2026-12-01T10:00:00Z"), task(2, "2026-12-03T09:00:00Z")],
            home: Default::default(),
        };
        let mut ui = CompanyUi::default();
        assert_eq!(ordered(&projects, &company, &ui), [0, 1, 2]);
        ui.order = vec!["site".into(), "booking".into()];
        assert_eq!(ordered(&projects, &company, &ui), [2, 0, 1], "unknown ids follow in folder order");
        ui.view.project_order = ProjectOrder::Name;
        assert_eq!(ordered(&projects, &company, &ui), [0, 1, 2]);
        ui.view.project_order = ProjectOrder::Recent;
        ui.order.clear();
        assert_eq!(ordered(&projects, &company, &ui), [2, 0, 1], "newest activity first; none last");
    }
}
