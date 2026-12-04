//! Foxes on projects: each fox gets its own hidden branch and folder per code project, made on
//! first use. "+ Add fox to project", the New fox dialog, and the fox header above the tabs.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{AnyElement, Context, Div, Entity, Focusable, FontWeight, Hsla, Window, div, img, prelude::*, px};
use loomfox_agents::SessionStatus;
use loomfox_core::fox::{self, GOD, NewFox};
use loomfox_core::{Level, WorktreeKind};

use super::Shell;
use crate::brand;
use crate::data::{self, FoxView, WorktreeRow};
use crate::icons::{CHEVRON_DOWN, PLUS, USER, USER_PLUS, icon};
use crate::tabs::OpenTab;
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dialog::Dialog;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::input::TextInput;
use crate::ui::label::Label;
use crate::ui::popover::{Align, Side};
use crate::ui::textarea::Textarea;
use crate::ui::tooltip::Tooltip;

pub(super) struct NewFoxForm {
    pub open: bool,
    pub name: Entity<TextInput>,
    pub role: Entity<TextInput>,
    pub model: Entity<TextInput>,
    pub memory: Entity<TextInput>,
    pub reports_to: String,
    pub reports_open: bool,
    /// Names of the checked skills.
    pub skills: HashSet<String>,
    /// Also give the fox a folder in this project (index into the company's projects).
    pub add_to: Option<usize>,
    /// The project "Add to …" offers; stays while the box is unticked.
    pub offer: Option<usize>,
    pub error: Option<String>,
    pub busy: bool,
    pub portrait: super::portraits::Picker,
}

impl NewFoxForm {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            open: false,
            name: cx.new(|cx| TextInput::new(cx).placeholder("Bram")),
            role: cx.new(|cx| TextInput::new(cx).placeholder("backend engineer")),
            model: cx.new(|cx| TextInput::new(cx).placeholder("default")),
            memory: cx.new(|cx| Textarea::new(cx).placeholder("Something this fox should always remember.")),
            reports_to: GOD.into(),
            reports_open: false,
            skills: HashSet::new(),
            add_to: None,
            offer: None,
            error: None,
            busy: false,
            portrait: super::portraits::Picker::new(None, None),
        }
    }
}

/// A fox's face: the portrait from `fox.toml` when there is one, else its initial in a rounded
/// square.
pub(super) fn fox_avatar(name: &str, portrait: Option<&PathBuf>, size: f32) -> AnyElement {
    face(name, portrait, size, px((size / 4.0).max(3.0)))
}

/// A fox's face cropped to a circle, for small badges.
pub(super) fn fox_badge(name: &str, portrait: Option<&PathBuf>, size: f32) -> AnyElement {
    face(name, portrait, size, px(size / 2.0))
}

fn face(name: &str, portrait: Option<&PathBuf>, size: f32, radius: gpui::Pixels) -> AnyElement {
    if let Some(portrait) = portrait {
        return img(portrait.clone()).flex_none().size(px(size)).rounded(radius).into_any_element();
    }
    let initial: String = name.chars().take(1).collect::<String>().to_uppercase();
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius)
        .bg(brand::fox_orange().opacity(0.16))
        .border_1()
        .border_color(brand::fox_orange().opacity(0.35))
        .text_color(brand::apricot())
        .text_size(px(size * 0.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initial)
        .into_any_element()
}

/// The user's own face, until "GOD" gets a portrait.
fn you_avatar(size: f32, theme: &Theme) -> AnyElement {
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(size / 4.0))
        .bg(theme.secondary)
        .border_1()
        .border_color(theme.border)
        .child(icon(USER).size(px(size * 0.55)).text_color(theme.muted_foreground))
        .into_any_element()
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Fox => "fox",
        Level::Company => "company",
        Level::Globe => "globe",
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

// Folders: one per (project, fox), made on first use.
impl Shell {
    /// Makes sure `fox` has its folder in project `project` (off the UI thread), reloads, then
    /// runs `then` with the folder. A git failure shows under the project in the sidebar.
    pub(super) fn with_fox_folder(
        &mut self,
        project: usize,
        fox: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(company) = self.current_company() else { return };
        let Some(project_path) = company.projects.get(project).map(|project| project.path.clone()) else { return };
        let foxes = company.foxes.clone();
        let root = self.root.clone();
        let fox_name = fox.clone();
        self.fox_error = None;
        let task = cx.background_executor().spawn(async move {
            let project = loomfox_core::Project { name: String::new(), kind: None, path: project_path };
            let folder = project.ensure_fox_folder(&fox, &foxes)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((folder, companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((folder, companies, git)) => {
                    this.apply(companies, git, cx);
                    let folder = this.row_path(&folder).unwrap_or(folder);
                    then(this, folder, window, cx);
                },
                Err(error) => {
                    this.fox_error = Some((project, folder_error(&fox_name, &error)));
                    cx.notify();
                },
            });
        })
        .detach();
    }

    /// The row whose folder is `folder` (compared canonically), as the sidebar has it.
    fn row_path(&self, folder: &std::path::Path) -> Option<PathBuf> {
        let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        self.rows()
            .iter()
            .find(|row| row.path.canonicalize().is_ok_and(|path| path == folder))
            .map(|row| row.path.clone())
    }

    /// "+ Add fox to project": the fox's folder, then a shell in it.
    pub(super) fn add_fox_to_project(
        &mut self,
        project: usize,
        fox: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_fox_folder(project, fox, window, cx, |this, folder, window, cx| {
            this.select_worktree(Some(folder), window, cx);
        });
    }

    /// The folder `fox` runs in on project `project`: the repo for None (your shell).
    pub(super) fn run_as(
        &mut self,
        project: usize,
        fox: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, Option<String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        match fox {
            None => {
                let repo = self
                    .rows()
                    .iter()
                    .find(|row| row.project == project && row.kind == WorktreeKind::Main)
                    .map(|row| row.path.clone());
                if let Some(repo) = repo {
                    then(self, repo, None, window, cx);
                }
            },
            Some(fox) => {
                let name = fox.clone();
                self.with_fox_folder(project, fox, window, cx, move |this, folder, window, cx| {
                    then(this, folder, Some(name), window, cx)
                })
            },
        }
    }
}

// New fox.
impl Shell {
    /// Opens New fox with "Add to {project}" ticked: `project`, else the selected row's, else the
    /// first code project.
    pub(super) fn open_new_fox(&mut self, project: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let project = project
            .or_else(|| self.selected_row().map(|row| row.project))
            .or_else(|| self.current_company().and_then(|company| company.code_projects().next().map(|(ix, _)| ix)));
        let form = &mut self.new_fox;
        form.open = true;
        form.error = None;
        form.busy = false;
        form.reports_to = GOD.into();
        form.skills.clear();
        form.add_to = project;
        form.offer = project;
        self.new_fox.portrait = super::portraits::Picker::new(self.current_company(), None);
        let form = &mut self.new_fox;
        for input in [&form.name, &form.role, &form.model, &form.memory] {
            input.update(cx, |input, cx| input.set_text("", window, cx));
        }
        cx.notify();
    }

    pub(super) fn create_new_fox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let form = &self.new_fox;
        let names: Vec<String> = company.profiles.iter().map(|profile| profile.name.clone()).collect();
        let name = match fox::validate_display_name(&form.name.read(cx).text(), &names) {
            Ok(name) => name,
            Err(error) => {
                self.new_fox.error = Some(error);
                cx.notify();
                return;
            },
        };
        let id = company.new_fox_id(&name);
        let new = NewFox {
            id: id.clone(),
            name,
            role: form.role.read(cx).text().trim().to_string(),
            reports_to: form.reports_to.clone(),
            model: form.model.read(cx).text().trim().to_string(),
            skills: company.skills.iter().filter(|skill| form.skills.contains(&skill.name)).cloned().collect(),
            memory: form.memory.read(cx).text().to_string(),
            portrait: form.portrait.portrait(),
        };
        let company_path = company.path.clone();
        let project = form.add_to.and_then(|ix| company.projects.get(ix).map(|project| (ix, project.path.clone())));
        let mut foxes = company.foxes.clone();
        foxes.push(id);
        let root = self.root.clone();
        self.new_fox.busy = true;
        self.new_fox.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            // The git step first: if it fails, no fox folder is left behind.
            let folder = match &project {
                Some((_, path)) => {
                    let project = loomfox_core::Project { name: String::new(), kind: None, path: path.clone() };
                    Some(project.ensure_fox_folder(&new.id, &foxes).map_err(|e| folder_error(&new.name, &e))?)
                },
                None => None,
            };
            fox::create_fox(&company_path, &new)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((folder, companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.new_fox.busy = false;
                match result {
                    Ok((folder, companies, git)) => {
                        this.new_fox.open = false;
                        this.apply(companies, git, cx);
                        if let Some(folder) = folder {
                            let folder = this.row_path(&folder).unwrap_or(folder);
                            this.select_worktree(Some(folder), window, cx);
                        }
                        cx.notify();
                    },
                    Err(error) => {
                        this.new_fox.error = Some(error);
                        cx.notify();
                    },
                }
            });
        })
        .detach();
    }

    /// "+ Add fox to project" under a project's rows: the company's foxes without a folder there.
    pub(super) fn add_fox_menu(&self, project: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else { return div().into_any_element() };
        let on_project: Vec<&str> =
            self.rows().iter().filter(|row| row.project == project).filter_map(|row| row.fox.as_deref()).collect();
        let open = self.add_fox_open == Some(project);
        let mut menu = DropdownMenu::new(("add-fox", project), open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(220.0))
            .trigger(header_button(
                ("add-fox-trigger", project),
                format!("hdr-addfox-{project}"),
                USER_PLUS,
                format!("Add fox to {}", company.projects.get(project).map(|p| p.name.as_str()).unwrap_or("project")),
                theme,
            ))
            .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                this.add_fox_open = open.then_some(project);
                cx.notify();
            }));
        let missing: Vec<String> =
            company.foxes.iter().filter(|fox| !on_project.contains(&fox.as_str())).cloned().collect();
        if missing.is_empty() {
            menu = menu.item(MenuItem::new("Every fox is on this project").disabled(true));
        }
        for fox in missing {
            let role = company.profile(&fox).and_then(|profile| profile.role.clone());
            let name = company.fox_name(&fox);
            let label = match role {
                Some(role) => format!("{name} · {role}"),
                None => name,
            };
            menu = menu.item(MenuItem::new(label).on_select(cx.listener(move |this, _, window, cx| {
                this.add_fox_open = None;
                this.add_fox_to_project(project, fox.clone(), window, cx);
            })));
        }
        menu.into_any_element()
    }

    /// A code project's heading: its name, then Add fox to project and New fox for it.
    pub(super) fn project_header(
        &self,
        project: usize,
        name: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let new_fox = div()
            .id(("new-fox-trigger", project))
            .on_click(cx.listener(move |this, _, window, cx| this.open_new_fox(Some(project), window, cx)))
            .child(header_button(
                ("new-fox-button", project),
                format!("hdr-newfox-{project}"),
                PLUS,
                "New fox".to_string(),
                theme,
            ));
        div()
            .flex()
            .items_center()
            .justify_between()
            .pl_2()
            .pt_2()
            .pb_1()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.muted_foreground)
                    .child(name.to_uppercase()),
            )
            .child(div().flex().items_center().gap_1().child(self.add_fox_menu(project, theme, cx)).child(new_fox))
            .into_any_element()
    }

    pub(super) fn new_fox_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else { return div().into_any_element() };
        let form = &self.new_fox;
        let field = |label: &'static str, input: AnyElement| {
            div().flex_1().min_w_0().flex().flex_col().gap_2().child(Label::new(label)).child(input)
        };
        let mut reports = DropdownMenu::new("nf-reports", form.reports_open)
            .side(Side::Bottom)
            .align(Align::Start)
            .width(px(200.0))
            .trigger(
                Button::new(
                    "nf-reports-trigger",
                    if form.reports_to == GOD { GOD.to_string() } else { company.fox_name(&form.reports_to) },
                )
                .variant(ButtonVariant::Outline)
                .trailing(icon(CHEVRON_DOWN).size(px(14.0)).text_color(theme.muted_foreground)),
            )
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.new_fox.reports_open = *open;
                cx.notify();
            }));
        let mut bosses = vec![GOD.to_string()];
        bosses.extend(company.foxes.iter().cloned());
        for boss in bosses {
            let label = if boss == GOD { "GOD (you)".to_string() } else { company.fox_name(&boss) };
            reports = reports.item(MenuItem::new(label).checked(form.reports_to == boss).on_select(cx.listener(
                move |this, _, _, cx| {
                    this.new_fox.reports_to = boss.clone();
                    this.new_fox.reports_open = false;
                    cx.notify();
                },
            )));
        }

        let skills: Vec<AnyElement> = if company.skills.is_empty() {
            vec![
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("No skills yet in your globe or company")
                    .into_any_element(),
            ]
        } else {
            company
                .skills
                .iter()
                .enumerate()
                .map(|(ix, skill)| {
                    let name = skill.name.clone();
                    Checkbox::new(("nf-skill", ix), form.skills.contains(&skill.name))
                        .label(skill.name.clone())
                        .description(format!("from the {}", level_name(skill.level)))
                        .on_toggle({
                            let this = cx.entity().downgrade();
                            move |on, _, cx| {
                                let name = name.clone();
                                let on = *on;
                                let _ = this.update(cx, |this, cx| {
                                    if on {
                                        this.new_fox.skills.insert(name);
                                    } else {
                                        this.new_fox.skills.remove(&name);
                                    }
                                    cx.notify();
                                });
                            }
                        })
                        .into_any_element()
                })
                .collect()
        };

        let add_to = form.offer.and_then(|ix| company.projects.get(ix).map(|project| (ix, project.name.clone())));
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nf-section-", &bounds))
            .child(field(
                "Portrait",
                self.portrait_picker(&form.portrait, |this| &mut this.new_fox.portrait, theme, cx),
            ))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field("Name", form.name.clone().into_any_element()))
                    .child(field("Role", form.role.clone().into_any_element())),
            )
            .child(
                // The id is derived from the name and can't be edited; shown so people know what
                // the folder and branch will be called. Kept tight under the Name field.
                div()
                    .id("nf-id")
                    .mt(px(-10.0))
                    .font_family(self.mono.clone())
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "id: {} · used for its folder and branch",
                        company.new_fox_id(&form.name.read(cx).text())
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nf-pair2-", &bounds))
                    .child(field("Reports to", reports.into_any_element()))
                    .child(field("Model (optional)", form.model.clone().into_any_element())),
            )
            .child(field(
                "Skills",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nf-skill-", &bounds))
                    .children(skills)
                    .into_any_element(),
            ))
            .child(field("First memory (optional)", form.memory.clone().into_any_element()))
            .when_some(add_to, |this, (ix, name)| {
                this.child(
                    Checkbox::new("nf-add-to", form.add_to.is_some())
                        .label(format!("Add to {name}"))
                        .description("Gives the fox its own folder in the project and opens a shell there.")
                        .on_toggle({
                            let this = cx.entity().downgrade();
                            move |on, _, cx| {
                                let on = *on;
                                let _ = this.update(cx, |this, cx| {
                                    this.new_fox.add_to = on.then_some(ix);
                                    cx.notify();
                                });
                            }
                        }),
                )
            })
            .when_some(form.error.clone(), |this, error| {
                this.child(
                    div()
                        .p_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(theme.destructive)
                        .text_xs()
                        .text_color(theme.destructive)
                        .child(error),
                )
            });
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nf-footer-", &bounds))
            .child(Button::new("nf-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.new_fox.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("nf-create", if form.busy { "Creating…" } else { "Create fox" })
                    .disabled(form.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.create_new_fox(window, cx))),
            );
        Dialog::new("new-fox", form.open)
            .width(px(520.0))
            .initial_focus(form.name.read(cx).focus_handle(cx))
            .title("New fox")
            .description(format!("A fox in {}, with its own skills and memory.", company.name))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.new_fox.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }
}

/// Git's message for a failed fox folder, without its progress lines ("Preparing worktree ...").
fn folder_error(fox: &str, error: &str) -> String {
    let detail: Vec<&str> = error
        .lines()
        .filter(|line| !line.starts_with("Preparing worktree"))
        .map(|line| line.strip_prefix("fatal: ").unwrap_or(line))
        .collect();
    format!("Couldn't give {fox} a folder here. git: {}", detail.join(" "))
}

/// A small muted icon button for a sidebar section header, brightening on hover, with a
/// tooltip. `probe` names it for the click checks.
fn header_button(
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

/// The display name of fox `id`, from its profile when loaded.
pub(super) fn display(profile: Option<&FoxView>, id: &str) -> String {
    profile.map(|profile| profile.name.clone()).unwrap_or_else(|| id.to_string())
}

// The fox header above the tabs.
impl Shell {
    pub(super) fn fox_header(&self, row: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let company = self.current_company();
        let project = self.project_of(row).map(|project| project.name.clone()).unwrap_or_default();
        let profile: Option<&FoxView> = row.fox.as_deref().and_then(|fox| company.and_then(|c| c.profile(fox)));
        let (git_line, git_color): (String, Hsla) = if row.kind == WorktreeKind::NotGit {
            ("not a git folder".into(), brand::apricot())
        } else {
            match self.git.get(&row.path) {
                Some(status) => (status.summary(), theme.muted_foreground),
                None => ("…".into(), theme.muted_foreground),
            }
        };
        // What the agent said with its last status, such as Claude's permission prompt.
        let detail = self.active_tab().and_then(OpenTab::terminal).and_then(|view| {
            let view = view.read(cx);
            (view.status() == SessionStatus::NeedsYou).then(|| view.status_detail().map(str::to_string)).flatten()
        });
        let (cwd, missing) = self.cwd(row);
        let note = missing.map(str::to_string).or(detail);
        let muted = |text: String| div().flex_none().text_color(theme.muted_foreground).child(text);

        let (face, name, role) = match (&row.fox, profile) {
            (Some(fox), profile) => (
                fox_avatar(&display(profile, fox), profile.and_then(|p| p.portrait.as_ref()), 28.0),
                display(profile, fox),
                profile.and_then(|p| p.role.clone()),
            ),
            (None, _) => (you_avatar(28.0, theme), "You".to_string(), Some("your shell".to_string())),
        };
        let who = match &row.fox {
            Some(fox) => {
                let fox = fox.clone();
                let avatar =
                    Tooltip::new("fox-portrait-tip", "Edit profile…").trigger(
                        div().id("fox-portrait").flex_none().cursor_pointer().child(face).on_click(
                            cx.listener(move |this, _, window, cx| this.open_profile(fox.clone(), window, cx)),
                        ),
                    );
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("fox-who-", &bounds))
                    .child(avatar)
                    .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(name))
            },
            None => div()
                .flex()
                .items_center()
                .gap_2()
                .child(face)
                .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(name)),
        };
        let path_tip = Tooltip::new("fox-path-tip", super::display_path(&cwd)).trigger(
            div()
                .id("fox-branch")
                .flex_none()
                .font_family(self.mono.clone())
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(row.label.clone()),
        );

        let counts = profile.map(|profile| {
            let by_level = |items: &[(String, Level)]| {
                [Level::Fox, Level::Company, Level::Globe]
                    .into_iter()
                    .filter_map(|level| {
                        let names: Vec<&str> =
                            items.iter().filter(|(_, l)| *l == level).map(|(name, _)| name.as_str()).collect();
                        (!names.is_empty()).then(|| format!("{}: {}", level_name(level), names.join(", ")))
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            let tip = format!(
                "Skills: {}. Memories: {}.",
                Some(by_level(&profile.skills)).filter(|text| !text.is_empty()).unwrap_or_else(|| "none".into()),
                Some(by_level(&profile.memories)).filter(|text| !text.is_empty()).unwrap_or_else(|| "none".into()),
            );
            Tooltip::new("fox-counts-tip", tip).trigger(
                div()
                    .id("fox-counts")
                    .flex_none()
                    .px_2()
                    .py(px(2.0))
                    .rounded(px(999.0))
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} · {}",
                        plural(profile.skills.len(), "skill", "skills"),
                        plural(profile.memories.len(), "memory", "memories")
                    )),
            )
        });

        div()
            .flex_none()
            .h(px(52.0))
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .border_b_1()
            .border_color(theme.border)
            .child(who)
            .when_some(role, |this, role| this.child(muted(role)))
            .child(muted(format!("· {project}")))
            .child(path_tip)
            .child(div().flex_none().text_xs().text_color(git_color).child(git_line))
            .child(div().flex_1().min_w(px(8.0)))
            .children(counts)
            // Shrinks first, so the IDE button always fits.
            .when_some(note, |this, note| {
                this.child(
                    div()
                        .flex_shrink(1.0)
                        .min_w(px(80.0))
                        .max_w(px(320.0))
                        .truncate()
                        .text_xs()
                        .text_color(brand::apricot())
                        .child(note),
                )
            })
            .child(
                div().flex_none().child(
                    Button::new("ide", "IDE")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .trailing(icon(CHEVRON_DOWN).size(px(14.0)).text_color(theme.foreground)),
                ),
            )
    }
}
