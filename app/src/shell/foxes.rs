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
use crate::icons::{CHEVRON_DOWN, icon};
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
    /// The agent its tasks start with (an installed agent's id).
    pub agent: Option<String>,
    pub agent_open: bool,
    /// Names of the checked skills.
    pub skills: HashSet<String>,
    pub error: Option<String>,
    pub busy: bool,
    pub portrait: super::portraits::Picker,
}

impl NewFoxForm {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            open: false,
            name: cx.new(|cx| TextInput::new(cx).placeholder("Any name")),
            role: cx.new(|cx| TextInput::new(cx).placeholder("What it does, e.g. writer, QA, designer")),
            model: cx.new(|cx| TextInput::new(cx).placeholder("default")),
            memory: cx.new(|cx| Textarea::new(cx).placeholder("Something this worker should always remember.")),
            reports_to: GOD.into(),
            reports_open: false,
            agent: None,
            agent_open: false,
            skills: HashSet::new(),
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

/// You (GOD): the picture in the app's folder (`avatar.png`, `.jpg` or `.webp`, no picker yet),
/// else the warm orb. Never a letter, which could be a worker's.
pub(super) fn you_avatar(size: f32, _theme: &Theme) -> AnyElement {
    let radius = px(size * 0.1875);
    if let Some(picture) = you_picture() {
        return img(picture).flex_none().size(px(size)).rounded(radius).into_any_element();
    }
    // A radial gradient, as rings from the dark rim in: cream to apricot to brown.
    const STEPS: usize = 14;
    let reach = size * std::f32::consts::FRAC_1_SQRT_2;
    let rings = (0..STEPS).map(|step| {
        let r = reach * 0.75 * (1.0 - step as f32 / STEPS as f32);
        div()
            .absolute()
            .left(px(size / 2.0 - r))
            .top(px(size / 2.0 - r))
            .size(px(2.0 * r))
            .rounded_full()
            .bg(orb_color(r / reach))
    });
    div()
        .flex_none()
        .relative()
        .overflow_hidden()
        .size(px(size))
        .rounded(radius)
        .bg(orb_color(1.0))
        .children(rings)
        .into_any_element()
}

/// The picture formats `avatar.{ext}` may have.
const PICTURE_EXTS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

thread_local! {
    /// The user's picture, looked up once and again after [`set_you_picture`].
    static PICTURE: std::cell::RefCell<Option<Option<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

/// The user's own picture in the app's folder, if they added one.
pub(super) fn you_picture() -> Option<PathBuf> {
    PICTURE.with(|picture| {
        picture
            .borrow_mut()
            .get_or_insert_with(|| {
                let dir = crate::ui_state::state_dir()?;
                PICTURE_EXTS.iter().map(|ext| dir.join(format!("avatar.{ext}"))).find(|path| path.is_file())
            })
            .clone()
    })
}

/// Keeps `file` (a PNG, JPEG or WebP of up to 5 MB) as the user's picture: `avatar.{ext}` in the
/// app's folder, replacing one of another format.
pub(super) fn set_you_picture(file: &std::path::Path) -> Result<(), String> {
    let portrait = fox::Portrait::from_file(file)?;
    let dir = crate::ui_state::state_dir().ok_or("No folder for Loomfox's settings.")?;
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    for ext in PICTURE_EXTS {
        let _ = std::fs::remove_file(dir.join(format!("avatar.{ext}")));
    }
    let path = dir.join(format!("avatar.{}", portrait.ext));
    loomfox_core::write_atomic(&path, &portrait.bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    PICTURE.with(|picture| *picture.borrow_mut() = None);
    Ok(())
}

/// The orb's color at `t` of the way from its center to its corner.
fn orb_color(t: f32) -> Hsla {
    let stops = [(0.18, 0xfff5df), (0.40, 0xffc28c), (0.75, 0x3a2a1f)];
    let rgb = |hex: u32| [(hex >> 16) as f32, ((hex >> 8) & 0xff) as f32, (hex & 0xff) as f32];
    let mix = |a: u32, b: u32, f: f32| {
        let (a, b) = (rgb(a), rgb(b));
        let c: Vec<u32> = (0..3).map(|i| (a[i] + (b[i] - a[i]) * f).round() as u32).collect();
        gpui::rgb((c[0] << 16) | (c[1] << 8) | c[2]).into()
    };
    if t <= stops[0].0 {
        return gpui::rgb(stops[0].1).into();
    }
    for pair in stops.windows(2) {
        let ((from, a), (to, b)) = (pair[0], pair[1]);
        if t <= to {
            return mix(a, b, (t - from) / (to - from));
        }
    }
    gpui::rgb(stops[2].1).into()
}

/// Where a skill comes from, as Hire worker's list says it.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::Fox => "Its own",
        Level::Company => "From the company",
        Level::Globe => "From your library",
    }
}

/// Names a new worker starts with, so hiring never waits on naming: short and neutral.
const SUGGESTED_NAMES: [&str; 12] =
    ["Morgan", "Riley", "Sage", "Quinn", "Avery", "Rowan", "Emery", "Parker", "Reese", "Jordan", "Casey", "Skyler"];

/// The first suggested name no worker in the company has yet; past the list, "Worker N".
pub(super) fn suggested_name(taken: &[String]) -> String {
    let free = |name: &str| !taken.iter().any(|other| other.trim().eq_ignore_ascii_case(name));
    SUGGESTED_NAMES
        .iter()
        .find(|name| free(name))
        .map(|name| name.to_string())
        .unwrap_or_else(|| (2..).map(|n| format!("Worker {n}")).find(|name| free(name)).unwrap_or_default())
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

// Rows and Run as.
impl Shell {
    /// The row whose folder is `folder` (compared canonically), as the sidebar has it.
    pub(super) fn row_path(&self, folder: &std::path::Path) -> Option<PathBuf> {
        let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        self.rows()
            .iter()
            .find(|row| row.path.canonicalize().is_ok_and(|path| path == folder))
            .map(|row| row.path.clone())
    }

    /// Where Run as runs on project `project`: the selected row when it is in that project and
    /// has a folder, else the repo. The fox only names who the session runs as; no folder is
    /// made for it (tasks have their own).
    pub(super) fn run_as(
        &mut self,
        project: usize,
        fox: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, Option<String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let selected =
            self.selected_row().filter(|row| row.project == project && row.exists).map(|row| row.path.clone());
        let repo = self
            .rows()
            .iter()
            .find(|row| row.project == project && row.kind == WorktreeKind::Main)
            .map(|row| row.path.clone());
        if let Some(folder) = selected.or(repo) {
            then(self, folder, fox, window, cx);
        }
    }
}

// New fox.
impl Shell {
    pub(super) fn open_new_fox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_new_fox(window, cx);
        self.new_fox.open = true;
        let handle = self.new_fox.name.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Hire worker's form, ready to go: a suggested name, the role Assistant, reporting to the
    /// user, the recommended agent and a fresh portrait.
    pub(super) fn reset_new_fox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &mut self.new_fox;
        form.error = None;
        form.busy = false;
        form.reports_to = GOD.into();
        form.skills.clear();
        form.agent_open = false;
        // Claude Code when it is installed (recommended), else the first installed agent.
        let installed = self.installed_agents();
        self.new_fox.agent =
            installed.iter().find(|spec| spec.id == "claude").or_else(|| installed.first()).map(|spec| spec.id.clone());
        self.new_fox.portrait = super::portraits::Picker::new(self.current_company(), None);
        let taken: Vec<String> =
            self.current_company().map(|company| company.profiles.iter().map(|fox| fox.name.clone()).collect()).unwrap_or_default();
        let form = &mut self.new_fox;
        for input in [&form.model, &form.memory] {
            input.update(cx, |input, cx| input.set_text("", window, cx));
        }
        form.name.update(cx, |input, cx| input.set_text(suggested_name(&taken), window, cx));
        form.role.update(cx, |input, cx| input.set_text("Assistant", window, cx));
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
            agent: form.agent.clone().unwrap_or_default(),
            skills: company.skills.iter().filter(|skill| form.skills.contains(&skill.name)).cloned().collect(),
            memory: form.memory.read(cx).text().to_string(),
            portrait: form.portrait.portrait(),
            ..NewFox::default()
        };
        let company_path = company.path.clone();
        let root = self.root.clone();
        self.new_fox.busy = true;
        self.new_fox.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            fox::create_fox(&company_path, &new)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.new_fox.busy = false;
                match result {
                    Ok((companies, git)) => {
                        this.new_fox.open = false;
                        this.apply(companies, git, cx);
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
                    if form.reports_to == GOD { self.user_label() } else { company.fox_name(&form.reports_to) },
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
            let label = if boss == GOD { self.user_label() } else { company.fox_name(&boss) };
            reports = reports.item(MenuItem::new(label).checked(form.reports_to == boss).on_select(cx.listener(
                move |this, _, _, cx| {
                    this.new_fox.reports_to = boss.clone();
                    this.new_fox.reports_open = false;
                    cx.notify();
                },
            )));
        }

        // The same portraits and agent chips as the setup flow's Hire step.
        let portraits = self.worker_portraits("nf-portrait", 40.0, true, theme, cx);
        let agent = self.worker_agent_chips("nf-agent", theme, cx);

        let skills: Vec<AnyElement> = if company.skills.is_empty() {
            vec![
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("No skills yet")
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
                        .description(level_name(skill.level))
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

        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nf-section-", &bounds))
            .child(field("Portrait", portraits))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(field("Name", form.name.clone().into_any_element()))
                    .child(field("Role", form.role.clone().into_any_element())),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("nf-pair2-", &bounds))
                    .child(field("Reports to", reports.into_any_element()))
                    .child(field("Model (optional)", form.model.clone().into_any_element())),
            )
            .child(field("Agent", agent))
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
                Button::new("nf-create", if form.busy { "Hiring…" } else { "Hire worker" })
                    .disabled(form.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.create_new_fox(window, cx))),
            );
        Dialog::new("new-fox", form.open)
            .width(px(520.0))
            .initial_focus(form.name.read(cx).focus_handle(cx))
            .title("Hire worker")
            .description(format!("A worker in {}, with its own skills and memory.", company.name))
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
            (None, _) => (self.user_avatar(28.0, theme), self.user_label(), Some("your shell".to_string())),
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

        // A fox's own skills and memories; for You, the company's and globe's (an empty id).
        let counts = match (&row.fox, profile) {
            (Some(_), Some(profile)) => Some((
                profile.id.clone(),
                if profile.skills.is_empty() && profile.memories.is_empty() {
                    "Add skills".to_string()
                } else {
                    format!(
                        "{} · {}",
                        plural(profile.skills.len(), "skill", "skills"),
                        plural(profile.memories.len(), "memory", "memories")
                    )
                },
            )),
            (None, _) => company.map(|_| (String::new(), "Skills & memories".to_string())),
            (Some(_), None) => None,
        };
        let counts = counts.map(|(id, label)| {
            Tooltip::new("fox-counts-tip", "Manage skills & memories").trigger(
                div()
                    .on_children_prepainted(|bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            crate::probe::record("fox-counts", *bounds);
                        }
                    })
                    .child(
                        div()
                            .id("fox-counts")
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .pl_2()
                            .pr_1()
                            .py(px(2.0))
                            .rounded(px(999.0))
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .cursor_pointer()
                            .hover(|style| style.bg(brand::panel_raised()).text_color(theme.foreground))
                            .child(label)
                            .child(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.muted_foreground))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_skills_sheet(id.clone(), window, cx)
                            })),
                    ),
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

#[cfg(test)]
mod tests {
    use super::suggested_name;

    #[test]
    fn a_new_worker_starts_with_a_free_neutral_name() {
        assert_eq!(suggested_name(&[]), "Morgan");
        assert_eq!(suggested_name(&["morgan".into(), "Riley".into()]), "Sage");
        let all: Vec<String> = super::SUGGESTED_NAMES.iter().map(|name| name.to_string()).collect();
        assert_eq!(suggested_name(&all), "Worker 2");
    }
}
