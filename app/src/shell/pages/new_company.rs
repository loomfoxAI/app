//! New company: a full page in five short steps (name, goal, first team, bring in your work,
//! review) with a live preview of the company on the right that follows what is typed, the part
//! that just changed outlined. Nothing is made until Create on the review step; × and Esc leave
//! with nothing made, and Back and each review row's Edit keep what was typed.

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui::{AnyElement, Context, Div, Entity, FocusHandle, FontWeight, Hsla, SharedString, Subscription, Window, div, img, prelude::*, px};
use loomfox_core::company_new::{self, NewCompany, Team};
use loomfox_core::project::{IconKind, ProjectIcon, initials};

use crate::shell::pages::onboarding::{pill_button, probed};
use crate::shell::molecules::project_tile::{SWATCHES, auto_swatch, tile};
use crate::shell::{COMPANIES_MODE, Shell};
use crate::tokens::brand;
use crate::tokens::icons::{CHECK, CHEVRON_DOWN, X, icon};
use crate::tokens::theme::Theme;
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::popover::Side;

const STEPS: [&str; 5] = ["Name", "Goal", "Team", "Work", "Review"];
/// The steps by number.
const TEAM: usize = 2;
const WORK: usize = 3;
const REVIEW: usize = 4;
const PREVIEW_W: f32 = 520.0;
/// The CEO's name until another is typed, and the sample portrait until you pick another.
const CEO_NAME: &str = "Reed";
const CEO_PORTRAIT: usize = 0;
const STARTERS: [&str; 5] =
    ["Ship a new app", "Grow a newsletter", "Run support for a product", "Research a market", "Maintain an open-source repo"];
/// Connectors shown as rows before More.
const FIRST_CONNECTORS: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) enum TeamChoice {
    #[default]
    Ceo,
    Pick,
    JustMe,
}

/// The part of the preview that just changed, outlined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) enum Spot {
    #[default]
    Name,
    Icon,
    Goal,
    Channel,
    Team,
    Projects,
    Connectors,
    /// The review step: nothing just changed.
    Review,
}

/// The CEO's first plan for a new company, running or failed.
pub(in crate::shell) struct KickoffRun {
    pub company: PathBuf,
    pub ceo: String,
    pub goal: String,
    pub error: Option<String>,
    pub run: u64,
}

impl Shell {
    /// The CEO of the company at `path` while it is still drafting the first plan: its id.
    pub(in crate::shell) fn drafting_ceo(&self, path: &std::path::Path) -> Option<&str> {
        self.kickoff.as_ref().filter(|kick| kick.company == path && kick.error.is_none()).map(|kick| kick.ceo.as_str())
    }
}

pub(in crate::shell) struct NewCo {
    pub step: usize,
    pub name: Entity<TextInput>,
    /// A swatch picked; None: the name's own colour.
    pub swatch: Option<usize>,
    pub image: Option<PathBuf>,
    /// The company whose settings are copied.
    pub copy_from: Option<PathBuf>,
    pub goal: Entity<TextInput>,
    pub goal_skipped: bool,
    pub channel: Entity<TextInput>,
    /// The channel was typed in, so it no longer follows the goal.
    pub channel_typed: bool,
    pub team: TeamChoice,
    /// The CEO's name, "Reed" to start, and sample portrait (an index into the samples).
    pub ceo: Entity<TextInput>,
    pub portrait: usize,
    pub agent: String,
    pub agent_open: bool,
    pub budget: Entity<TextInput>,
    /// Projects of other companies to share, by folder.
    pub projects: BTreeSet<PathBuf>,
    /// Folders of your own to add as projects.
    pub folders: Vec<PathBuf>,
    pub clone: Option<Entity<TextInput>>,
    pub connectors: BTreeSet<String>,
    pub all_connectors: bool,
    pub work_skipped: bool,
    pub spot: Spot,
    pub error: Option<String>,
    /// The mode to go back to on cancel.
    pub back: usize,
    pub focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    /// Opens New company (the menu's New Company…, the rail's +).
    pub(in crate::shell) fn open_new_company(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = |placeholder: &'static str, cx: &mut Context<Self>| cx.new(|cx| TextInput::new(cx).placeholder(placeholder));
        let name = input("Company name", cx);
        let goal = input("One sentence about what you’re working on", cx);
        let channel = input("channel-name", cx);
        let budget = cx.new(|cx| TextInput::new(cx).placeholder("No limit").default_value("100"));
        let ceo = cx.new(|cx| TextInput::new(cx).placeholder(CEO_NAME).default_value(CEO_NAME));
        let mut subscriptions = Vec::new();
        for (field, spot) in
            [(&name, Spot::Name), (&goal, Spot::Goal), (&channel, Spot::Channel), (&budget, Spot::Team), (&ceo, Spot::Team)]
        {
            subscriptions.push(cx.subscribe_in(field, window, move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Submit(_) => this.new_company_continue(window, cx),
                InputEvent::Change(_) => this.new_company_typed(spot, cx),
            }));
        }
        let agent = self.installed_agents().first().map(|spec| spec.id.clone()).unwrap_or_else(|| "claude".into());
        let focus = cx.focus_handle();
        self.new_co = Some(NewCo {
            step: 0,
            name,
            swatch: None,
            image: None,
            copy_from: None,
            goal,
            goal_skipped: false,
            channel,
            channel_typed: false,
            team: TeamChoice::Ceo,
            ceo,
            portrait: CEO_PORTRAIT,
            agent,
            agent_open: false,
            budget,
            projects: BTreeSet::new(),
            folders: Vec::new(),
            clone: None,
            connectors: BTreeSet::new(),
            all_connectors: false,
            work_skipped: false,
            spot: Spot::Name,
            error: None,
            back: self.mode,
            focus,
            _subscriptions: subscriptions,
        });
        self.new_company_focus(window, cx);
        cx.notify();
    }

    /// × and Esc: nothing was made, so nothing to undo.
    pub(in crate::shell) fn cancel_new_company(&mut self, cx: &mut Context<Self>) {
        if let Some(new) = self.new_co.take() {
            self.mode = new.back;
        }
        cx.notify();
    }

    fn new_company_typed(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let Some(new) = self.new_co.as_mut() else { return };
        new.error = None;
        match spot {
            // The channel follows the goal until it is typed in.
            Spot::Goal if !new.channel_typed => {
                new.goal_skipped = false;
                let derived = company_new::channel_name(&new.goal.read(cx).text());
                let channel = new.channel.clone();
                channel.update(cx, |input, cx| input.prefill(derived, cx));
            },
            Spot::Channel => {
                let typed = new.channel.read(cx).text().to_string();
                let derived = company_new::channel_name(&new.goal.read(cx).text());
                // The goal filling it in isn't the channel being typed.
                if typed == derived {
                    cx.notify();
                    return;
                }
                new.channel_typed = true;
            },
            _ => {},
        }
        new.spot = spot;
        cx.notify();
    }

    /// Focus for the step: its first field, else the page (so Enter and Esc still work).
    fn new_company_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = self.new_co.as_ref() else { return };
        let handle = match new.step {
            0 => gpui::Focusable::focus_handle(new.name.read(cx), cx),
            1 => gpui::Focusable::focus_handle(new.goal.read(cx), cx),
            _ => new.focus.clone(),
        };
        window.focus(&handle, cx);
    }

    /// The names of the companies already there, for the name check before the last step.
    fn new_company_name_error(&self, cx: &gpui::App) -> Option<String> {
        let new = self.new_co.as_ref()?;
        let name = new.name.read(cx).text().trim().to_string();
        if name.is_empty() {
            return Some("Give the company a name.".into());
        }
        let others: Vec<String> = self.companies.iter().map(|company| company.name.clone()).collect();
        loomfox_core::fox::validate_display_name(&name, &others)
            .err()
            .map(|error| error.replace("a bot called", "a company called"))
    }

    pub(in crate::shell) fn new_company_continue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.new_co.as_ref().map(|new| new.step) else { return };
        let name_error = if step == 0 { self.new_company_name_error(cx) } else { None };
        if let Some(error) = name_error {
            if let Some(new) = self.new_co.as_mut() {
                new.error = Some(error);
            }
            cx.notify();
            return;
        }
        if let Some(new) = self.new_co.as_mut().filter(|_| step == 1) {
            new.goal_skipped = new.goal.read(cx).text().trim().is_empty();
        }
        let team_error = if step != TEAM {
            None
        } else if self.new_company_budget(cx).is_err() {
            Some("The budget is a number of dollars, or leave it empty for no limit.".to_string())
        } else {
            self.new_co
                .as_ref()
                .filter(|new| new.team == TeamChoice::Ceo)
                .and_then(|new| loomfox_core::fox::validate_display_name(&ceo_name(&new.ceo.read(cx).text()), &[]).err())
                .map(|error| error.replace("the name", "the CEO’s name").replace("The name", "The CEO’s name"))
        };
        if let Some(error) = team_error {
            if let Some(new) = self.new_co.as_mut() {
                new.error = Some(error);
            }
            cx.notify();
            return;
        }
        if step + 1 >= STEPS.len() {
            self.new_company_create(window, cx);
            return;
        }
        self.new_company_step(step + 1, window, cx);
    }

    fn new_company_step(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = self.new_co.as_mut() else { return };
        new.step = step;
        new.error = None;
        new.spot = [Spot::Name, Spot::Goal, Spot::Team, Spot::Projects, Spot::Review][step.min(REVIEW)];
        if step == WORK {
            new.work_skipped = false;
        }
        self.new_company_focus(window, cx);
        cx.notify();
    }

    fn new_company_skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = self.new_co.as_mut() else { return };
        match new.step {
            1 => {
                new.goal_skipped = true;
                self.new_company_step(2, window, cx);
            },
            WORK => {
                new.work_skipped = true;
                self.new_company_step(REVIEW, window, cx);
            },
            _ => {},
        }
    }

    /// The budget field: None when empty (no limit).
    fn new_company_budget(&self, cx: &gpui::App) -> Result<Option<f64>, ()> {
        let Some(new) = self.new_co.as_ref() else { return Ok(None) };
        let text = new.budget.read(cx).text().trim().trim_start_matches('$').replace(',', "");
        if text.is_empty() {
            return Ok(None);
        }
        text.parse::<f64>().ok().filter(|value| value.is_finite() && *value > 0.0).map(Some).ok_or(())
    }

    /// The goal as it will be made: empty when skipped.
    fn new_company_goal(&self, cx: &gpui::App) -> String {
        self.new_co
            .as_ref()
            .filter(|new| !new.goal_skipped)
            .map(|new| new.goal.read(cx).text().trim().to_string())
            .unwrap_or_default()
    }

    /// The copied company's budget, if it has one.
    fn new_company_copied_budget(&self) -> Option<&loomfox_core::usage::BudgetSettings> {
        let from = self.new_co.as_ref()?.copy_from.as_ref()?;
        self.companies.iter().find(|company| &company.path == from)?.home.budget.as_ref()
    }

    /// The share of the budget that alerts: the copied company's, else the usual 80%.
    fn new_company_alert_pct(&self) -> u64 {
        self.new_company_copied_budget().map_or(company_new::SOFT_ALERT_PCT, |budget| budget.soft_alert_pct)
    }

    /// The monthly limit the company will have: the one typed, else a copied one (an empty field
    /// keeps it). Err while the field isn't a number.
    fn new_company_limit(&self, cx: &gpui::App) -> Result<Option<f64>, ()> {
        let typed = self.new_company_budget(cx)?;
        Ok(effective_budget(typed, self.new_company_copied_budget().map(|budget| budget.monthly_usd)))
    }

    /// The names of the projects picked: shared ones, then folders. None when Work was skipped.
    fn new_company_projects(&self, new: &NewCo) -> Vec<String> {
        if new.work_skipped {
            return Vec::new();
        }
        self.companies
            .iter()
            .flat_map(|company| company.projects.iter())
            .filter(|project| new.projects.contains(&project.path))
            .map(|project| project.name.clone())
            .chain(new.folders.iter().filter_map(|path| path.file_name().map(|name| name.to_string_lossy().to_string())))
            .collect()
    }

    /// The names of the connectors picked, in list order. None when Work was skipped.
    fn new_company_connectors(new: &NewCo) -> Vec<(String, String)> {
        if new.work_skipped {
            return Vec::new();
        }
        loomfox_core::worker::catalog()
            .iter()
            .filter(|entry| new.connectors.contains(&entry.id))
            .map(|entry| (entry.id.clone(), entry.name.clone()))
            .collect()
    }

    /// The company as the page has it now.
    fn new_company_spec(&self, cx: &gpui::App) -> Option<NewCompany> {
        let new = self.new_co.as_ref()?;
        let name = new.name.read(cx).text().trim().to_string();
        let icon = match &new.image {
            Some(path) => Some(ProjectIcon { kind: IconKind::Avatar, value: path.to_string_lossy().to_string(), color: None }),
            None => new.swatch.map(|ix| ProjectIcon {
                kind: IconKind::Letters,
                value: String::new(),
                color: Some(SWATCHES[ix].0.to_string()),
            }),
        };
        let (goal, channel) = if new.goal_skipped {
            (String::new(), String::new())
        } else {
            (new.goal.read(cx).text().trim().to_string(), new.channel.read(cx).text().to_string())
        };
        let team = match new.team {
            TeamChoice::Ceo => Team::Ceo {
                name: ceo_name(&new.ceo.read(cx).text()),
                agent: new.agent.clone(),
                portrait: loomfox_core::fox::Portrait::from_bytes(crate::shell::molecules::portraits::SAMPLES[new.portrait].to_vec()).ok(),
            },
            TeamChoice::Pick => Team::Pick,
            TeamChoice::JustMe => Team::JustMe,
        };
        let (projects, folders, connectors) = if new.work_skipped {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            (new.projects.iter().cloned().collect(), new.folders.clone(), new.connectors.iter().cloned().collect())
        };
        Some(NewCompany {
            name,
            icon,
            copy_from: new.copy_from.clone(),
            goal,
            channel,
            team,
            monthly_usd: self.new_company_budget(cx).ok().flatten(),
            projects,
            folders,
            connectors,
        })
    }

    /// The last button: makes the company, then lands on its Home.
    fn new_company_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.new_company_spec(cx) else { return };
        let globe = match self.current_company().map(|company| company.globe.clone()) {
            Some(globe) => Ok(globe),
            None => self.first_globe(),
        };
        let made = globe.and_then(|globe| company_new::create(&globe, &spec));
        let made = match made {
            Ok(made) => made,
            Err(error) => {
                if let Some(new) = self.new_co.as_mut() {
                    new.error = Some(error);
                }
                cx.notify();
                return;
            },
        };
        let Some(new) = self.new_co.take() else { return };
        let clone_url = (!new.work_skipped)
            .then(|| new.clone.as_ref().map(|url| url.read(cx).text().trim().to_string()))
            .flatten()
            .filter(|url| !url.is_empty());
        let companies = crate::data::load(self.root.clone());
        let git = crate::data::statuses(&companies);
        self.apply(companies, git, cx);
        if let Some(ix) = self.companies.iter().position(|company| company.path == made.dir) {
            self.select_company(ix, window, cx);
        }
        self.mode = COMPANIES_MODE;
        self.go(crate::shell::templates::companies::Page::Home, cx);
        if let Some(ceo) = made.ceo.clone().filter(|_| !spec.goal.is_empty()) {
            self.kickoff = Some(KickoffRun { company: made.dir.clone(), ceo, goal: spec.goal.clone(), error: None, run: 0 });
            self.start_kickoff(window, cx);
        }
        if spec.team == Team::Pick {
            self.open_hire(None, window, cx);
            let goal = spec.goal.clone();
            self.hire.brief.update(cx, |input, cx| input.set_text(goal, window, cx));
        }
        // A clone takes a while and asks about the repository's hooks: the usual Clone from URL,
        // filled in (over Hire a worker when that opened too).
        if let Some(url) = clone_url {
            self.go_code(cx);
            self.open_clone_project(window, cx);
            self.tasks.new_project.url.update(cx, |input, cx| input.set_text(url, window, cx));
        }
        cx.notify();
    }

    /// The CEO drafts the first hires and tasks in one sandboxed call (no tools, read-only, a
    /// time limit) and files each as an approval. Nothing else runs.
    pub(in crate::shell) fn start_kickoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kick) = self.kickoff.as_mut() else { return };
        kick.run += 1;
        kick.error = None;
        let (run, company, ceo, goal) = (kick.run, kick.company.clone(), kick.ceo.clone(), kick.goal.clone());
        let mine = company.clone();
        let fail = |this: &mut Self, error: String, cx: &mut Context<Self>| {
            if let Some(kick) = this.kickoff.as_mut() {
                kick.error = Some(error);
            }
            cx.notify();
        };
        let writer = match self.hire_writer() {
            Ok(writer) => writer,
            Err(error) => return fail(self, error, cx),
        };
        let args = match loomfox_core::hire::one_shot_args(&writer.agent, &writer.model, &writer.system) {
            Ok(args) => args,
            Err(error) => return fail(self, error, cx),
        };
        let name = self.current_company().map(|company| company.name.clone()).unwrap_or_default();
        let taken: Vec<String> = self
            .current_company()
            .map(|company| company.profiles.iter().map(|fox| fox.name.clone()).collect())
            .unwrap_or_default();
        let prompt = loomfox_core::hire::full_prompt(&writer.agent, &writer.system, &company_new::kickoff_prompt(&name, &goal, &taken));
        let scratch = loomfox_core::hire::scratch_dir(&crate::ui_state::state_dir().unwrap_or_else(std::env::temp_dir));
        let command = writer.command.clone();
        let task = cx.background_executor().spawn(async move {
            let (program, path) = crate::shell::pages::hire_page::agent_program(&command)?;
            let reply = loomfox_core::hire::run(&program, &args, &prompt, &path, &scratch, crate::shell::pages::hire_page::DRAFT_TIMEOUT)?;
            let kickoff = company_new::parse_kickoff(&reply)?;
            let channel = company_new::first_channel(&company);
            let trash = loomfox_core::project::trash_dir();
            company_new::file_kickoff(&company, &ceo, &kickoff, channel.as_deref(), trash.as_deref())
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                // Only this company's latest call: another company made meanwhile has its own.
                if this.kickoff.as_ref().is_none_or(|kick| kick.run != run || kick.company != mine) {
                    return;
                }
                match result {
                    Ok(_) => {
                        this.kickoff = None;
                        this.reload(cx);
                    },
                    Err(error) => fail(this, error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_company_image(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use as icon".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update(cx, |this, cx| {
                if let Some(new) = this.new_co.as_mut() {
                    new.image = Some(path);
                    new.spot = Spot::Icon;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pick_company_folder(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update(cx, |this, cx| {
                if let Some(new) = this.new_co.as_mut() {
                    if !new.folders.contains(&path) {
                        new.folders.push(path);
                    }
                    new.spot = Spot::Projects;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

// Drawing.
impl Shell {
    pub(in crate::shell) fn new_company_page(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(new) = self.new_co.as_ref() else { return div().into_any_element() };
        let step = new.step;
        let name = new.name.read(cx).text().trim().to_string();
        let ceo = ceo_name(&new.ceo.read(cx).text());
        let (title, line): (String, String) = match step {
            0 => ("Name your company".into(), "A company is a team of bots with its own goals, channels and budget.".into()),
            1 => ("What are you building?".into(), "One sentence is enough. Bots see this as the reason they’re here.".into()),
            TEAM => ("Who should work on it?".into(), "Start with a CEO who builds the team with you, or set it up yourself.".into()),
            WORK => ("Bring in your work".into(), "Pick the code and tools this company can use. Everything here is optional.".into()),
            _ => (
                format!("{} is ready.", name_or(&name, "Your company")),
                review_line(new.team, &ceo, !self.new_company_goal(cx).is_empty()),
            ),
        };
        let body = match step {
            0 => self.new_company_name_step(new, theme, cx),
            1 => self.new_company_goal_step(new, theme, cx),
            TEAM => self.new_company_team_step(new, theme, window, cx),
            WORK => self.new_company_work_step(new, theme, cx),
            _ => self.new_company_review_step(new, theme, cx),
        };
        let primary = if step == REVIEW { format!("Create {}", name_or(&name, "company")) } else { "Continue ↵".into() };
        let ghost = |id: &'static str, label: &'static str, border: bool| {
            div()
                .id(id)
                .px_3()
                .py(px(6.0))
                .rounded_full()
                .when(border, |this| this.border_1().border_color(theme.border))
                .text_sm()
                .text_color(if border { theme.foreground } else { theme.muted_foreground })
                .cursor_pointer()
                .hover(|this| this.text_color(theme.foreground))
                .child(label)
        };
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .when(step > 0, |this| {
                this.child(probed(
                    "nc-back",
                    ghost("nc-back", "Back", true).on_click(cx.listener(move |this, _, window, cx| {
                        this.new_company_step(step - 1, window, cx);
                    })),
                ))
            })
            .when(step == 1 || step == WORK, |this| {
                let label = if step == 1 { "Skip for now" } else { "Skip, I’ll do it later" };
                this.child(probed(
                    "nc-skip",
                    ghost("nc-skip", label, false)
                        .on_click(cx.listener(|this, _, window, cx| this.new_company_skip(window, cx))),
                ))
            })
            .child(div().flex_1())
            .child(probed(
                "nc-next",
                pill_button("nc-next", primary, false, cx.listener(|this, _, window, cx| this.new_company_continue(window, cx))),
            ));
        let form = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .px(px(56.0))
            .py(px(28.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("New company")
                    .child(div().flex_1())
                    .child(probed(
                        "nc-cancel",
                        div()
                            .id("nc-cancel")
                            .p_1()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|this| this.bg(theme.muted))
                            .child(icon(X).size(px(16.0)).text_color(theme.muted_foreground))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_new_company(cx))),
                    )),
            )
            .child(div().mt(px(22.0)).child(self.new_company_stepper(step, theme, cx)))
            .child(
                div()
                    .mt(px(40.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_family(crate::tokens::fonts::headline())
                            .text_size(px(32.0))
                            .line_height(px(36.0))
                            .text_color(brand::cream())
                            .child(title),
                    )
                    .child(div().text_color(theme.muted_foreground).child(line)),
            )
            .child(
                div()
                    .id("nc-body")
                    .mt(px(28.0))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(18.0))
                    .child(body)
                    .when_some(new.error.clone(), |this, error| {
                        this.child(probed("nc-error", div().text_sm().text_color(theme.destructive).child(error)))
                    }),
            )
            .child(div().pt_4().child(footer));
        div()
            .id("new-company")
            .track_focus(&new.focus)
            .key_context("NewCompany")
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => this.cancel_new_company(cx),
                    "enter" if this.new_co.as_ref().is_some_and(|new| new.focus.is_focused(window)) => {
                        this.new_company_continue(window, cx)
                    },
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .flex_1()
            .min_h_0()
            .flex()
            .bg(theme.background)
            .child(form)
            .child(self.new_company_preview(new, theme, cx))
            .into_any_element()
    }

    fn new_company_stepper(&self, step: usize, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().items_center().gap(px(10.0));
        for (ix, label) in STEPS.iter().enumerate() {
            if ix > 0 {
                row = row.child(div().flex_1().min_w(px(16.0)).h(px(1.0)).bg(theme.border));
            }
            let done = ix < step;
            let here = ix == step;
            let dot = div()
                .size(px(20.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border(px(1.5))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .map(|this| {
                    if done {
                        this.bg(theme.foreground).border_color(theme.foreground).child(icon(CHECK).size(px(11.0)).text_color(theme.background))
                    } else if here {
                        this.border_color(theme.foreground).text_color(theme.foreground).child((ix + 1).to_string())
                    } else {
                        this.border_color(theme.border).text_color(theme.muted_foreground).child((ix + 1).to_string())
                    }
                });
            let item = div()
                .id(("nc-step", ix))
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if here { theme.foreground } else { theme.muted_foreground })
                .child(dot)
                .child(*label)
                .when(done, |this| {
                    this.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| this.new_company_step(ix, window, cx)))
                });
            row = row.child(probed(format!("nc-step-{ix}"), item));
        }
        row
    }

    fn new_company_name_step(&self, new: &NewCo, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let name = new.name.read(cx).text().trim().to_string();
        let letters = if name.is_empty() { "?".to_string() } else { initials(&name) };
        let big = match &new.image {
            Some(path) => img(path.clone()).size(px(44.0)).rounded(px(10.0)).into_any_element(),
            None => tile(&letters, swatch_icon(new.swatch).as_ref(), 44.0),
        };
        let swatches = SWATCHES.iter().enumerate().map(|(ix, (key, _, fg))| {
            let on = new.image.is_none() && new.swatch.unwrap_or_else(|| auto_swatch(&letters)) == ix;
            let color: Hsla = gpui::rgb(*fg).into();
            probed(
                format!("nc-swatch-{ix}"),
                div()
                    .id(SharedString::from(format!("nc-swatch-{key}")))
                    .size(px(26.0))
                    .rounded(px(7.0))
                    .bg(color)
                    .cursor_pointer()
                    .when(on, |this| this.border_2().border_color(theme.foreground))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(new) = this.new_co.as_mut() {
                            new.swatch = Some(ix);
                            new.image = None;
                            new.spot = Spot::Icon;
                        }
                        cx.notify();
                    })),
            )
        });
        let upload = chip("nc-upload", "Upload image", false, theme)
            .on_click(cx.listener(|this, _, _, cx| this.pick_company_image(cx)));
        let blank = chip("nc-copy-none", "Nothing, a blank company", new.copy_from.is_none(), theme).on_click(cx.listener(
            |this, _, _, cx| {
                if let Some(new) = this.new_co.as_mut() {
                    new.copy_from = None;
                }
                cx.notify();
            },
        ));
        let copies = self.companies.iter().enumerate().map(|(ix, company)| {
            let path = company.path.clone();
            let monthly = company.home.budget.as_ref().map(|budget| budget.monthly_usd);
            probed(
                format!("nc-copy-{ix}"),
                chip(("nc-copy", ix), &format!("Copy settings from {}", company.name), new.copy_from.as_ref() == Some(&path), theme)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(new) = this.new_co.as_mut() {
                            new.copy_from = Some(path.clone());
                            if let Some(monthly) = monthly {
                                let budget = new.budget.clone();
                                budget.update(cx, |input, cx| input.set_text(format!("{}", monthly.round() as i64), window, cx));
                            }
                        }
                        cx.notify();
                    })),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(field(
                "Company name",
                probed("nc-name", div().w_full().max_w(px(480.0)).child(new.name.clone())),
                Some("You can change it later. Your projects and bots stay where they are."),
                theme,
            ))
            .child(field(
                "Icon",
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(big)
                    .children(swatches)
                    .child(div().ml(px(6.0)).child(probed("nc-upload", upload))),
                None,
                theme,
            ))
            .child(field(
                "Start from",
                div().flex().flex_wrap().gap_2().child(probed("nc-copy-none", blank)).children(copies),
                Some("Copying brings skills, connectors and budget rules. Never its tasks or chats."),
                theme,
            ))
            .into_any_element()
    }

    fn new_company_goal_step(&self, new: &NewCo, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let starters = STARTERS.iter().enumerate().map(|(ix, text)| {
            probed(
                format!("nc-starter-{ix}"),
                chip(("nc-starter", ix), text, false, theme).on_click(cx.listener(move |this, _, window, cx| {
                    let Some(goal) = this.new_co.as_ref().map(|new| new.goal.clone()) else { return };
                    goal.update(cx, |input, cx| input.set_text(text.to_string(), window, cx));
                    this.new_company_typed(Spot::Goal, cx);
                })),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(field(
                "What are you working on right now?",
                probed("nc-goal", div().w_full().max_w(px(560.0)).child(new.goal.clone())),
                Some("This becomes the company’s first goal and its first channel. Your CEO plans from it."),
                theme,
            ))
            // Starters, after "Try" in the same row.
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().text_color(theme.muted_foreground).child("Try"))
                    .children(starters),
            )
            .child(field(
                "First channel",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(theme.muted_foreground).child("#"))
                    .child(probed("nc-channel", div().w(px(240.0)).child(new.channel.clone())))
                    .child(div().text_xs().text_color(theme.muted_foreground).child("from your answer · edit if you like")),
                None,
                theme,
            ))
            .into_any_element()
    }

    fn new_company_team_step(&self, new: &NewCo, theme: &Theme, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let name = new.name.read(cx).text().trim().to_string();
        let company = name_or(&name, "the company");
        let ceo_name = ceo_name(&new.ceo.read(cx).text());
        let option = |choice: TeamChoice, ix: usize, title: &'static str, line: String, extra: Option<AnyElement>| {
            let on = new.team == choice;
            probed(
                format!("nc-team-{ix}"),
                div()
                    .id(("nc-team", ix))
                    .w_full()
                    .max_w(px(620.0))
                    .flex()
                    .gap(px(14.0))
                    .px_4()
                    .py(px(14.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(if on { brand::fox_orange() } else { theme.border })
                    .bg(if on { gpui::rgb(0x1a1510).into() } else { theme.card })
                    .cursor_pointer()
                    .child(
                        div()
                            .mt(px(2.0))
                            .size(px(16.0))
                            .flex_none()
                            .rounded_full()
                            .map(|this| {
                                if on {
                                    this.border(px(5.0)).border_color(brand::fox_orange())
                                } else {
                                    this.border(px(1.5)).border_color(theme.muted_foreground.opacity(0.5))
                                }
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(div().text_sm().text_color(theme.muted_foreground).child(line))
                            .children(extra.filter(|_| on)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(new) = this.new_co.as_mut() {
                            new.team = choice;
                            new.spot = Spot::Team;
                        }
                        cx.notify();
                    })),
            )
        };
        let label = self.agent_label(&new.agent);
        let trigger = div()
            .id("nc-agent")
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_full()
            .border_1()
            .border_color(theme.border)
            .text_sm()
            .cursor_pointer()
            .child(crate::shell::atoms::logos::agent_mark(&new.agent, &label, 14.0))
            .child(label)
            .child(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.muted_foreground));
        let mut menu = DropdownMenu::new("nc-agent-menu", new.agent_open)
            .side(Side::Bottom)
            .width(px(200.0))
            .trigger(probed("nc-agent", trigger))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if let Some(new) = this.new_co.as_mut() {
                    new.agent_open = *open;
                }
                cx.notify();
            }));
        let installed = self.installed_agents();
        let agents: Vec<String> = if installed.is_empty() {
            crate::shell::organisms::worker_settings::AGENTS.iter().map(|id| id.to_string()).collect()
        } else {
            installed.iter().map(|spec| spec.id.clone()).collect()
        };
        for id in agents {
            let label = self.agent_label(&id);
            menu = menu.item(MenuItem::new(label).checked(new.agent == id).on_select(cx.listener(move |this, _, _, cx| {
                if let Some(new) = this.new_co.as_mut() {
                    new.agent = id.clone();
                    new.agent_open = false;
                }
                cx.notify();
            })));
        }
        // The sample portraits, as a bot's settings show them: the picked one ringed.
        let portraits = (0..crate::shell::molecules::portraits::SAMPLES.len()).map(|ix| {
            let on = new.portrait == ix;
            probed(
                format!("nc-portrait-{ix}"),
                div()
                    .id(("nc-portrait", ix))
                    .flex_none()
                    .size(px(28.0))
                    .rounded_full()
                    .overflow_hidden()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if on { brand::fox_orange() } else { gpui::transparent_black() })
                    .child(img(crate::shell::molecules::portraits::sample_image(ix)).size_full().rounded_full())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(new) = this.new_co.as_mut() {
                            new.portrait = ix;
                            new.team = TeamChoice::Ceo;
                            new.spot = Spot::Team;
                        }
                        cx.notify();
                    })),
            )
        });
        let ceo = div()
            .mt_2()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .text_sm()
                    .child(img(crate::shell::molecules::portraits::sample_image(new.portrait)).size(px(40.0)).rounded(px(8.0)))
                    .child(probed("nc-ceo-name", div().w(px(180.0)).child(new.ceo.clone())))
                    .child(div().text_color(theme.muted_foreground).child("CEO · plans and hands out work"))
                    .child(div().flex_1())
                    .child(menu),
            )
            .child(div().flex().flex_wrap().gap(px(6.0)).children(portraits))
            .child(div().text_xs().text_color(theme.muted_foreground).child(format!("Asleep until you create {company}")))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!("{ceo_name} suggests the rest from your goal. You approve each hire.")),
            )
            .into_any_element();
        let pick = div()
            .mt_1()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(format!("After you create {company}, Hire opens with your goal filled in."))
            .into_any_element();
        let alert = self.new_company_alert_pct();
        let budget_set = matches!(self.new_company_limit(cx), Ok(Some(_)));
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(option(
                TeamChoice::Ceo,
                0,
                "Hire a CEO to start",
                format!(
                    "Recommended. {ceo_name} reads your goal, proposes the team and drafts the first tasks. Nothing runs until you approve."
                ),
                Some(ceo),
            ))
            .child(option(TeamChoice::Pick, 1, "Pick bots myself", "Choose each bot yourself.".into(), Some(pick)))
            .child(option(
                TeamChoice::JustMe,
                2,
                "Just me for now",
                "An empty company. Hire anyone later from the org chart.".into(),
                None,
            ))
            .child(
                div()
                    .mt_1()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().w(px(130.0)).text_sm().font_weight(FontWeight::SEMIBOLD).child("Monthly budget"))
                    .child(div().text_color(theme.muted_foreground).child("$"))
                    .child(probed("nc-budget", div().w(px(90.0)).child(new.budget.clone())))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("for the whole company · bots pause at the limit"),
                    ),
            )
            // No alert without a limit.
            .when(budget_set, |this| {
                this.child(div().text_sm().text_color(theme.muted_foreground).child(format!(
                    "You get a heads-up at {alert}%. Every hire still needs your approval."
                )))
            })
            .into_any_element()
    }

    fn new_company_work_step(&self, new: &NewCo, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        // Other companies' projects that can be shared, once each by their files.
        let mut seen = BTreeSet::new();
        let shareable: Vec<(PathBuf, String)> = self
            .companies
            .iter()
            .flat_map(|company| company.projects.iter())
            .filter_map(|project| {
                let opened = loomfox_core::Project::open(project.path.clone());
                let files = company_new::shared_files(&opened)?;
                seen.insert(files).then(|| (project.path.clone(), project.name.clone()))
            })
            .collect();
        let shared = shareable.into_iter().enumerate().map(|(ix, (path, name))| {
            let on = new.projects.contains(&path);
            probed(
                format!("nc-project-{ix}"),
                chip(("nc-project", ix), &if on { format!("✓ {name}") } else { name }, on, theme).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(new) = this.new_co.as_mut() {
                            if !new.projects.remove(&path) {
                                new.projects.insert(path.clone());
                            }
                            new.spot = Spot::Projects;
                        }
                        cx.notify();
                    },
                )),
            )
        });
        let folders = new.folders.iter().enumerate().map(|(ix, path)| {
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            probed(
                format!("nc-folder-{ix}"),
                chip(("nc-folder", ix), &format!("✓ {name}"), true, theme).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(new) = this.new_co.as_mut().filter(|new| ix < new.folders.len()) {
                        new.folders.remove(ix);
                    }
                    cx.notify();
                })),
            )
        });
        let add_folder =
            chip("nc-add-folder", "+ Add a folder", false, theme).on_click(cx.listener(|this, _, _, cx| this.pick_company_folder(cx)));
        let add_clone = chip("nc-add-clone", "+ Clone from URL", new.clone.is_some(), theme).on_click(cx.listener(
            |this, _, window, cx| {
                let Some(new) = this.new_co.as_mut() else { return };
                if new.clone.take().is_none() {
                    let url = cx.new(|cx| TextInput::new(cx).placeholder("https://github.com/you/repo.git"));
                    let handle = gpui::Focusable::focus_handle(url.read(cx), cx);
                    window.focus(&handle, cx);
                    new.clone = Some(url);
                }
                new.spot = Spot::Projects;
                cx.notify();
            },
        ));
        let catalog = loomfox_core::worker::catalog();
        let shown = if new.all_connectors { catalog.len() } else { FIRST_CONNECTORS.min(catalog.len()) };
        let rows = catalog.iter().take(shown).enumerate().map(|(ix, entry)| {
            let on = new.connectors.contains(&entry.id);
            let id = entry.id.clone();
            let button = if on {
                chip(("nc-connector", ix), "✓ Added", true, theme)
            } else {
                chip(("nc-connector", ix), "Add", false, theme)
            }
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(new) = this.new_co.as_mut() {
                    if !new.connectors.remove(&id) {
                        new.connectors.insert(id.clone());
                    }
                    new.spot = Spot::Connectors;
                }
                cx.notify();
            }));
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .py(px(10.0))
                .border_t_1()
                .border_color(theme.border)
                .child(crate::shell::atoms::logos::connector_mark(&entry.id, &entry.name, 30.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(entry.name.clone()))
                        .child(div().text_xs().truncate().text_color(theme.muted_foreground).child(entry.description.clone())),
                )
                .child(probed(format!("nc-connector-{ix}"), button))
        });
        let more = (!new.all_connectors && catalog.len() > FIRST_CONNECTORS).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .py(px(10.0))
                .border_t_1()
                .border_color(theme.border)
                .child(div().text_sm().text_color(theme.muted_foreground).child("More"))
                .children(catalog.iter().skip(FIRST_CONNECTORS).map(|entry| crate::shell::atoms::logos::connector_mark(&entry.id, &entry.name, 26.0)))
                .child(div().flex_1())
                .child(probed(
                    "nc-browse-all",
                    chip("nc-browse-all", "Browse all", false, theme).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(new) = this.new_co.as_mut() {
                            new.all_connectors = true;
                        }
                        cx.notify();
                    })),
                ))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(field(
                "Projects",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(shared)
                            .children(folders)
                            .child(probed("nc-add-folder", add_folder))
                            .child(probed("nc-add-clone", add_clone)),
                    )
                    .when_some(new.clone.clone(), |this, url| {
                        this.child(probed("nc-clone-url", div().w_full().max_w(px(480.0)).child(url)))
                    }),
                Some("Bots can only work in projects you add. Your projects in other companies are listed; adding one shares it."),
                theme,
            ))
            .child(
                div()
                    .max_w(px(620.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .mb(px(6.0))
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Connectors"))
                            .child(div().text_xs().text_color(theme.muted_foreground).child("optional · per company")),
                    )
                    .children(rows)
                    .children(more),
            )
            .into_any_element()
    }

    /// The last step: the CEO, awake, over everything picked, each part with an Edit back to its
    /// step.
    fn new_company_review_step(&self, new: &NewCo, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ceo = ceo_name(&new.ceo.read(cx).text());
        let copied_from = new
            .copy_from
            .as_ref()
            .and_then(|from| self.companies.iter().find(|company| &company.path == from))
            .map(|company| company.name.clone());
        let channel = if new.goal_skipped { String::new() } else { company_new::clean_channel(&new.channel.read(cx).text()) };
        let clone_url = new.clone.as_ref().map(|url| url.read(cx).text().trim().to_string()).filter(|url| !url.is_empty());
        let connectors: Vec<String> = Self::new_company_connectors(new).into_iter().map(|(_, name)| name).collect();
        let rows = summary_rows(&Summary {
            name: new.name.read(cx).text().trim().to_string(),
            copied_from,
            goal: self.new_company_goal(cx),
            channel,
            team: new.team,
            ceo: ceo.clone(),
            agent: self.agent_label(&new.agent),
            budget: self.new_company_limit(cx).ok().flatten(),
            work_skipped: new.work_skipped,
            projects: self.new_company_projects(new),
            clone_url,
            connectors,
        });
        let awake = (new.team == TeamChoice::Ceo).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(16.0))
                .child(
                    img(crate::shell::molecules::portraits::sample_image(new.portrait))
                        .size(px(72.0))
                        .rounded(px(8.0))
                        .border_2()
                        .border_color(brand::fox_orange()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .font_family(crate::tokens::fonts::headline())
                                .text_size(px(22.0))
                                .text_color(brand::cream())
                                .child(ceo.clone()),
                        )
                        .child(div().text_sm().text_color(brand::apricot()).child("CEO · awake")),
                )
        });
        let summary = rows.into_iter().enumerate().map(|(ix, (label, value, step))| {
            div()
                .flex()
                .items_center()
                .gap(px(16.0))
                .px_4()
                .py(px(11.0))
                .when(ix > 0, |this| this.border_t_1().border_color(theme.border))
                .child(div().w(px(96.0)).flex_none().text_sm().text_color(theme.muted_foreground).child(label))
                .child(div().flex_1().min_w_0().truncate().child(value))
                .child(probed(
                    format!("nc-edit-{}", label.to_lowercase()),
                    div()
                        .id(("nc-edit", ix))
                        .text_sm()
                        .text_color(brand::fox_orange())
                        .cursor_pointer()
                        .hover(|this| this.underline())
                        .child("Edit")
                        .on_click(cx.listener(move |this, _, window, cx| this.new_company_step(step, window, cx))),
                ))
        });
        div()
            .max_w(px(620.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            .children(awake)
            .child(div().flex().flex_col().rounded(px(10.0)).border_1().border_color(theme.border).bg(theme.card).children(summary))
            .into_any_element()
    }

    /// The company as it will look: a mini rail, sidebar and Home, the part just changed outlined.
    fn new_company_preview(&self, new: &NewCo, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let name = new.name.read(cx).text().trim().to_string();
        let shown_name = if name.is_empty() { "Your company".to_string() } else { name.clone() };
        let goal = if new.goal_skipped { String::new() } else { new.goal.read(cx).text().trim().to_string() };
        let channel = if new.goal_skipped { String::new() } else { company_new::clean_channel(&new.channel.read(cx).text()) };
        let spot = new.spot;
        let outline = |this: Div, at: Spot| {
            if spot == at {
                this.border_1().border_dashed().border_color(brand::fox_orange()).rounded(px(6.0))
            } else {
                this.border_1().border_color(gpui::transparent_black())
            }
        };
        let letters = if name.is_empty() { "?".to_string() } else { initials(&name) };
        let own_tile = match &new.image {
            Some(path) => img(path.clone()).size(px(26.0)).rounded(px(7.0)).into_any_element(),
            None => tile(&letters, swatch_icon(new.swatch).as_ref(), 26.0),
        };
        let rail = div()
            .w(px(44.0))
            .flex_none()
            .border_r_1()
            .border_color(theme.border)
            .py(px(10.0))
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .children(self.companies.iter().map(|company| crate::shell::molecules::project_tile::company_tile(company, 26.0)))
            .child(outline(div().p(px(2.0)), Spot::Icon).child(own_tile));
        let quiet = theme.muted_foreground.opacity(0.6);
        let label = |text: &'static str| div().px_2().pt(px(10.0)).pb(px(2.0)).text_size(px(10.5)).text_color(theme.muted_foreground).child(text);
        let item = |text: String, color: Hsla| div().px_2().py(px(3.0)).text_size(px(12.5)).text_color(color).child(text);
        let ceo = ceo_name(&new.ceo.read(cx).text());
        // The team shows once the step that picks it is reached.
        let team = match new.team {
            _ if new.step < 2 => item("Just you".into(), quiet),
            TeamChoice::Ceo => div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .text_size(px(12.5))
                .child(img(crate::shell::molecules::portraits::sample_image(new.portrait)).size(px(16.0)).rounded(px(4.0)))
                .child(ceo.clone())
                .child(div().flex_1())
                .child(div().text_size(px(11.0)).text_color(theme.muted_foreground).child("CEO")),
            TeamChoice::Pick => item("You pick the team".into(), theme.muted_foreground),
            TeamChoice::JustMe => item("Just you".into(), quiet),
        };
        let projects = self.new_company_projects(new);
        let sidebar = div()
            .w(px(150.0))
            .flex_none()
            .border_r_1()
            .border_color(theme.border)
            .px(px(6.0))
            .py(px(12.0))
            .flex()
            .flex_col()
            .child(
                outline(div().mx_1().mb_2().px_1(), Spot::Name)
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(shown_name.clone()),
            )
            .child(item("Needs you".into(), theme.foreground))
            .child(item("Home".into(), theme.foreground).bg(theme.muted).rounded(px(6.0)))
            .child(label("Channels"))
            .when(!channel.is_empty(), |this| {
                this.child(outline(div(), Spot::Channel).child(item(format!("# {channel}"), theme.muted_foreground)))
            })
            .child(item("# general".into(), quiet))
            .when(!projects.is_empty(), |this| {
                this.child(label("Projects")).child(
                    outline(div().flex().flex_col(), Spot::Projects)
                        .children(projects.iter().map(|name| item(name.clone(), theme.muted_foreground).truncate())),
                )
            })
            .child(label("Team"))
            .child(outline(div(), Spot::Team).child(team));
        let connectors: Vec<AnyElement> = Self::new_company_connectors(new)
            .into_iter()
            .map(|(id, name)| {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(crate::shell::atoms::logos::connector_mark(&id, &name, 14.0))
                    .child(name)
                    .into_any_element()
            })
            .collect();
        // This month's spend against the budget, once the step that sets it is reached.
        let spend = self.new_company_limit(cx).ok().filter(|_| new.step >= TEAM).map(|budget| {
            outline(div().px_1().flex().flex_col().gap_1(), Spot::Team)
                .child(div().h(px(4.0)).rounded(px(2.0)).bg(theme.card))
                .child(div().text_size(px(11.0)).text_color(theme.muted_foreground).child(budget_line(budget)))
        });
        let card = match new.team {
            TeamChoice::Ceo if !goal.is_empty() && new.step >= 2 => div()
                .flex()
                .gap_2()
                .p(px(10.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border)
                .child(img(crate::shell::molecules::portraits::sample_image(new.portrait)).size(px(20.0)).rounded(px(5.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .line_height(px(17.0))
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{ceo} will draft the first tasks for “{goal}”{}.",
                            if channel.is_empty() { String::new() } else { format!(" and post them in #{channel}") }
                        )),
                ),
            _ => div()
                .p(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .text_xs()
                .text_center()
                .text_color(theme.muted_foreground)
                .child("Your Home fills in as you answer."),
        };
        let home = div()
            .flex_1()
            .min_w_0()
            .px(px(14.0))
            .py(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .font_family(crate::tokens::fonts::headline())
                    .text_size(px(20.0))
                    .text_color(brand::cream())
                    .truncate()
                    .child(shown_name),
            )
            .child(outline(div().px_1(), Spot::Goal).text_xs().truncate().map(|this| {
                if goal.is_empty() {
                    this.text_color(quiet).child("◎ Add a goal")
                } else {
                    this.child(div().flex().gap_1().child(div().text_color(brand::apricot()).child("◎")).child(goal.clone()))
                }
            }))
            .child(card)
            .children(spend)
            .when(!connectors.is_empty(), |this| {
                this.child(outline(div().flex().flex_wrap().gap_1().p_1(), Spot::Connectors).children(connectors))
            })
            .child(div().h(px(8.0)).rounded(px(4.0)).bg(theme.card))
            .child(div().h(px(8.0)).w(gpui::relative(0.7)).rounded(px(4.0)).bg(theme.card));
        div()
            .w(px(PREVIEW_W))
            .flex_none()
            .border_l_1()
            .border_color(theme.border)
            .bg(gpui::rgb(0x0d0d0e))
            .p(px(28.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            // The preview: it updates as you type.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .overflow_hidden()
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(rail)
                    .child(sidebar)
                    .child(home),
            )
            .into_any_element()
    }
}

/// The CEO's name as typed, else Reed.
fn ceo_name(typed: &str) -> String {
    match typed.trim() {
        "" => CEO_NAME.to_string(),
        name => name.to_string(),
    }
}

/// `name`, or `fallback` while nothing is typed.
fn name_or<'a>(name: &'a str, fallback: &'a str) -> &'a str {
    if name.is_empty() { fallback } else { name }
}

/// Whole dollars without cents: `$100`, `$12.50`.
fn dollars(amount: f64) -> String {
    if amount.fract() == 0.0 { format!("${amount:.0}") } else { format!("${amount:.2}") }
}

/// The limit the company gets: the one typed, else the copied company's.
fn effective_budget(typed: Option<f64>, copied: Option<f64>) -> Option<f64> {
    typed.or(copied)
}

/// The preview's spend line: nothing spent yet, against the budget.
fn budget_line(budget: Option<f64>) -> String {
    match budget {
        Some(limit) => format!("$0 of {} this month", dollars(limit)),
        None => "No monthly limit".into(),
    }
}

/// Under "{name} is ready.": what happens after Create.
fn review_line(team: TeamChoice, ceo: &str, has_goal: bool) -> String {
    match team {
        TeamChoice::Ceo if has_goal => {
            format!("After you create it, {ceo} drafts the first tasks and the people you need. Nothing runs until you approve.")
        },
        TeamChoice::Ceo => format!("After you create it, give {ceo} a goal and {ceo} drafts the first tasks. Nothing runs until you approve."),
        TeamChoice::Pick => "After you create it, Hire opens with your goal filled in.".into(),
        TeamChoice::JustMe => "Nothing is made until you create it. You can hire anyone later.".into(),
    }
}

/// What the review step lists.
struct Summary {
    name: String,
    copied_from: Option<String>,
    goal: String,
    channel: String,
    team: TeamChoice,
    ceo: String,
    agent: String,
    budget: Option<f64>,
    work_skipped: bool,
    projects: Vec<String>,
    clone_url: Option<String>,
    connectors: Vec<String>,
}

/// The review rows: a label, what was picked, and the step its Edit goes back to.
fn summary_rows(summary: &Summary) -> Vec<(&'static str, String, usize)> {
    let name = match &summary.copied_from {
        Some(from) => format!("{} · settings copied from {from}", summary.name),
        None => summary.name.clone(),
    };
    let goal = match (summary.goal.as_str(), summary.channel.as_str()) {
        ("", _) => "Skipped".to_string(),
        (goal, "") => goal.to_string(),
        (goal, channel) => format!("{goal} · #{channel}"),
    };
    let who = match summary.team {
        TeamChoice::Ceo => format!("CEO {} on {}", summary.ceo, summary.agent),
        TeamChoice::Pick => "You pick bots after creating".into(),
        TeamChoice::JustMe => "Just you for now".into(),
    };
    let budget = match summary.budget {
        Some(limit) => format!("{} a month", dollars(limit)),
        None => "no monthly limit".into(),
    };
    let listed = |items: Vec<String>| if items.is_empty() { "None".to_string() } else { items.join(", ") };
    let (work, connectors) = if summary.work_skipped {
        ("Skipped".to_string(), "Skipped".to_string())
    } else {
        (
            listed(summary.projects.iter().cloned().chain(summary.clone_url.clone()).collect()),
            listed(summary.connectors.clone()),
        )
    };
    vec![
        ("Name", name, 0),
        ("Goal", goal, 1),
        ("Team", format!("{who} · {budget}"), TEAM),
        ("Work", work, WORK),
        ("Connectors", connectors, WORK),
    ]
}

fn swatch_icon(swatch: Option<usize>) -> Option<ProjectIcon> {
    swatch.map(|ix| ProjectIcon { kind: IconKind::Letters, value: String::new(), color: Some(SWATCHES[ix].0.to_string()) })
}

/// A label, the control, and a hint under it.
fn field(label: &str, control: impl IntoElement, hint: Option<&str>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(label.to_string()))
        .child(control)
        .when_some(hint, |this, hint| this.child(div().text_xs().text_color(theme.muted_foreground).child(hint.to_string())))
}

/// A round chip: chalk when on.
fn chip(id: impl Into<gpui::ElementId>, label: &str, on: bool, theme: &Theme) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.0))
        .px_3()
        .py(px(6.0))
        .rounded_full()
        .border_1()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|this| {
            if on {
                this.bg(theme.foreground).border_color(theme.foreground).text_color(theme.background)
            } else {
                this.border_color(theme.border).text_color(theme.muted_foreground).hover(|this| this.text_color(theme.foreground))
            }
        })
        .child(label.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary() -> Summary {
        Summary {
            name: "Northwind".into(),
            copied_from: None,
            goal: "Launch our online store".into(),
            channel: "launch-online".into(),
            team: TeamChoice::Ceo,
            ceo: "Morgan".into(),
            agent: "Claude Code".into(),
            budget: Some(100.0),
            work_skipped: false,
            projects: vec!["storefront".into()],
            clone_url: None,
            connectors: vec!["GitHub".into(), "Stripe".into()],
        }
    }

    #[test]
    fn the_ceo_is_reed_until_another_name_is_typed() {
        assert_eq!(ceo_name(""), "Reed");
        assert_eq!(ceo_name("   "), "Reed");
        assert_eq!(ceo_name(" Morgan "), "Morgan");
    }

    #[test]
    fn the_preview_spends_nothing_yet_against_the_budget() {
        assert_eq!(budget_line(Some(100.0)), "$0 of $100 this month");
        assert_eq!(budget_line(Some(12.5)), "$0 of $12.50 this month");
        assert_eq!(budget_line(None), "No monthly limit");
    }

    #[test]
    fn review_lists_each_step_with_an_edit_back_to_it() {
        let rows = summary_rows(&summary());
        let labels: Vec<_> = rows.iter().map(|(label, _, step)| (*label, *step)).collect();
        assert_eq!(labels, [("Name", 0), ("Goal", 1), ("Team", TEAM), ("Work", WORK), ("Connectors", WORK)]);
        assert_eq!(rows[0].1, "Northwind");
        assert_eq!(rows[1].1, "Launch our online store · #launch-online");
        assert_eq!(rows[2].1, "CEO Morgan on Claude Code · $100 a month");
        assert_eq!(rows[3].1, "storefront");
        assert_eq!(rows[4].1, "GitHub, Stripe");
        assert!(STEPS.len() == REVIEW + 1, "Create is on the review step");
    }

    #[test]
    fn review_says_what_was_skipped_or_left_empty() {
        let skipped = Summary { goal: String::new(), channel: String::new(), work_skipped: true, ..summary() };
        let rows = summary_rows(&skipped);
        assert_eq!(rows[1].1, "Skipped");
        assert_eq!((rows[3].1.as_str(), rows[4].1.as_str()), ("Skipped", "Skipped"));
        let empty = Summary {
            team: TeamChoice::JustMe,
            budget: None,
            projects: Vec::new(),
            clone_url: Some("https://github.com/you/repo.git".into()),
            connectors: Vec::new(),
            copied_from: Some("Kitsune".into()),
            ..summary()
        };
        let rows = summary_rows(&empty);
        assert_eq!(rows[0].1, "Northwind · settings copied from Kitsune");
        assert_eq!(rows[2].1, "Just you for now · no monthly limit");
        assert_eq!(rows[3].1, "https://github.com/you/repo.git");
        assert_eq!(rows[4].1, "None");
    }

    #[test]
    fn an_empty_budget_keeps_a_copied_limit() {
        assert_eq!(effective_budget(Some(100.0), Some(250.0)), Some(100.0));
        assert_eq!(effective_budget(None, Some(250.0)), Some(250.0));
        assert_eq!(effective_budget(None, None), None);
    }

    #[test]
    fn the_review_line_follows_the_team() {
        assert!(review_line(TeamChoice::Ceo, "Morgan", true).starts_with("After you create it, Morgan drafts the first tasks"));
        assert!(review_line(TeamChoice::Pick, "Morgan", true).contains("Hire opens with your goal filled in"));
    }
}
