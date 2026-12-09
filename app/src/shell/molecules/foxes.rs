//! Foxes on projects: each fox gets its own hidden branch and folder per code project, made on
//! first use. "+ Add fox to project", the New fox dialog, and the fox header above the tabs.

use loomfox_core::platform::RealPath;
use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{AnyElement, Context, Div, Entity, FontWeight, Hsla, Window, div, img, prelude::*, px};
use loomfox_agents::SessionStatus;
use loomfox_core::fox::{self, GOD, NewFox};
use loomfox_core::WorktreeKind;

use crate::shell::Shell;
use crate::tokens::brand;
use crate::data::{self, FoxView, WorktreeRow};
use crate::tokens::icons::{CHEVRON_DOWN, icon};
use crate::tabs::OpenTab;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::input::TextInput;
use crate::ui::textarea::Textarea;
use crate::ui::tooltip::Tooltip;

pub(in crate::shell) struct NewFoxForm {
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
    pub portrait: crate::shell::molecules::portraits::Picker,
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
            portrait: crate::shell::molecules::portraits::Picker::new(None, None),
        }
    }
}

/// A fox's face: the portrait from `fox.toml` when there is one, else its initial in a rounded
/// square.
pub(in crate::shell) fn fox_avatar(name: &str, portrait: Option<&PathBuf>, size: f32) -> AnyElement {
    face(name, portrait, size, px((size / 4.0).max(3.0)))
}

/// A fox's face cropped to a circle, for small badges.
pub(in crate::shell) fn fox_badge(name: &str, portrait: Option<&PathBuf>, size: f32) -> AnyElement {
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
pub(in crate::shell) fn you_avatar(size: f32, _theme: &Theme) -> AnyElement {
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
pub(in crate::shell) fn you_picture() -> Option<PathBuf> {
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
pub(in crate::shell) fn set_you_picture(file: &std::path::Path) -> Result<(), String> {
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

/// Names a new worker starts with, so hiring never waits on naming: short and neutral.
const SUGGESTED_NAMES: [&str; 12] =
    ["Morgan", "Riley", "Sage", "Quinn", "Avery", "Rowan", "Emery", "Parker", "Reese", "Jordan", "Casey", "Skyler"];

/// The first suggested name no worker in the company has yet; past the list, "Worker N".
pub(in crate::shell) fn suggested_name(taken: &[String]) -> String {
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
    pub(in crate::shell) fn row_path(&self, folder: &std::path::Path) -> Option<PathBuf> {
        let folder = folder.real_path().unwrap_or_else(|_| folder.to_path_buf());
        self.rows()
            .iter()
            .find(|row| row.path.real_path().is_ok_and(|path| path == folder))
            .map(|row| row.path.clone())
    }

    /// Where Run as runs on project `project`: the selected row when it is in that project and
    /// has a folder, else the repo. The fox only names who the session runs as; no folder is
    /// made for it (tasks have their own).
    pub(in crate::shell) fn run_as(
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
    /// Hire a worker: Settings › Hire a worker, reporting to you.
    pub(in crate::shell) fn open_new_fox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_hire(None, window, cx);
    }

    /// Hire worker's form, ready to go: a suggested name, the role Assistant, reporting to the
    /// user, the recommended agent and a fresh portrait.
    pub(in crate::shell) fn reset_new_fox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        self.new_fox.portrait = crate::shell::molecules::portraits::Picker::new(self.current_company(), None);
        let taken: Vec<String> =
            self.current_company().map(|company| company.profiles.iter().map(|fox| fox.name.clone()).collect()).unwrap_or_default();
        let form = &mut self.new_fox;
        for input in [&form.model, &form.memory] {
            input.update(cx, |input, cx| input.set_text("", window, cx));
        }
        form.name.update(cx, |input, cx| input.set_text(suggested_name(&taken), window, cx));
        form.role.update(cx, |input, cx| input.set_text("Assistant", window, cx));
    }

    pub(in crate::shell) fn create_new_fox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let mut new = NewFox {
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
        // The Hire page's sections: checked before anything is written.
        let add = match self.hire_extras(&mut new, cx) {
            Ok(add) => add,
            Err(error) => {
                self.new_fox.error = Some(error);
                cx.notify();
                return;
            },
        };
        let root = self.root.clone();
        self.new_fox.busy = true;
        self.new_fox.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            // Connectors picked from the list join the company with the worker.
            for id in &add {
                let entry = loomfox_core::worker::entry(id).ok_or_else(|| format!("{id} isn't in the connectors list."))?;
                loomfox_core::worker::add_connector(&company_path, loomfox_core::worker::Connector::from_entry(entry, false))?;
            }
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
                        this.close_settings(cx);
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
}

/// The display name of fox `id`, from its profile when loaded.
pub(in crate::shell) fn display(profile: Option<&FoxView>, id: &str) -> String {
    profile.map(|profile| profile.name.clone()).unwrap_or_else(|| id.to_string())
}

// The fox header above the tabs.
impl Shell {
    pub(in crate::shell) fn fox_header(&self, row: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> Div {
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

        // After the name: the agent at work in the tab (its own, or one started in its shell),
        // else a worker's role; a bare shell of yours says nothing more.
        let agent = self.active_tab().and_then(OpenTab::terminal).and_then(|view| {
            let view = view.read(cx);
            match view.launch() {
                crate::shell::organisms::terminal_view::Launch::Agent(spec) => Some(spec.name.clone()),
                crate::shell::organisms::terminal_view::Launch::Shell => view.front_agent().map(|spec| spec.name.clone()),
            }
        });
        let (face, name, role) = match (&row.fox, profile) {
            (Some(fox), profile) => (
                fox_avatar(&display(profile, fox), profile.and_then(|p| p.portrait.as_ref()), 28.0),
                display(profile, fox),
                agent.or_else(|| profile.and_then(|p| p.role.clone())),
            ),
            (None, _) => (self.user_avatar(28.0, theme), self.user_label(), agent),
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
        let path_tip = Tooltip::new("fox-path-tip", crate::shell::display_path(&cwd)).trigger(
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
            .when_some(role, |this, role| this.child(muted(format!("· {role}"))))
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
