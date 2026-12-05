//! First-run setup: a full-window flow on first launch (company, agents, the `loomfox` command,
//! the Loomfox skill, done), a Finish setup card and footer nudge while the command or the skill
//! is missing, and the same steps under Settings › Setup and in the + menu's search.
//!
//! The flow follows Orca's onboarding (one step at a time with progress marks, "Set up later",
//! Escape asking "Skip setup?" with "No, keep going", ⌘↵ to continue); the work itself is
//! `loomfox_core::setup` and `loomfox_core::agent_skill`, the same code `loomfox setup` and
//! `loomfox skills` run. Nothing is installed without a click, agents are never installed (their
//! docs open in the browser), and every check runs off the UI thread.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AnyElement, ClipboardItem, Context, Div, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, SharedString, Window,
    div, prelude::*, px,
};
use loomfox_agents::catalog::{self, AgentSpec};
use loomfox_core::agent_skill::{self, State as SkillState, Target};
use loomfox_core::setup::{self, CliLink, ShellKind, Verified};

use super::Shell;
use super::menu::agent_mark;
use crate::brand;
use crate::icons::{ARROW_LEFT, CHECK, CIRCLE_ALERT, CIRCLE_DASHED, COPY, EXTERNAL_LINK, TERMINAL, X, icon};
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::dialog::Dialog;
use crate::ui::input::TextInput;
use crate::ui_state::SetupRecord;

pub(super) const STEPS: [&str; 7] =
    ["Welcome", "Agents", "First worker", "First project", "Command line", "Skills", "Done"];
const WELCOME: usize = 0;
const AGENTS: usize = 1;
pub(super) const WORKER: usize = 2;
pub(super) const PROJECT: usize = 3;
const CLI: usize = 4;
const SKILLS: usize = 5;
const DONE: usize = 6;

/// The first prompt of "Try it".
const TRY_PROMPT: &str = "Use the loomfox CLI to list my projects";
/// How long an agent may take to print its version.
const VERSION_TIMEOUT: Duration = Duration::from_secs(4);
/// Recommended in this order, when found.
const RECOMMENDED: [&str; 4] = ["claude", "codex", "gemini", "opencode"];

/// One agent of the catalog, as found on the login shell's PATH.
#[derive(Clone, Debug)]
pub(super) struct AgentFound {
    pub id: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct SkillRow {
    pub target: Target,
    pub state: SkillState,
    /// Lines only in the installed copy, lines only in this build's.
    pub diff: Option<(usize, usize)>,
}

/// Everything setup checks, read in one go off the UI thread.
#[derive(Clone, Debug)]
pub(super) struct SetupStatus {
    pub home: PathBuf,
    pub bin: PathBuf,
    /// The CLI inside this app's bundle (or next to a development build).
    pub target: Option<PathBuf>,
    pub link: CliLink,
    pub shell: String,
    pub rc: Option<PathBuf>,
    pub rc_has_block: bool,
    pub line: String,
    /// Whether the bin folder is on the login shell's PATH; None when the shell didn't answer.
    pub on_path: Option<bool>,
    pub verified: Option<Verified>,
    pub skills_home: PathBuf,
    pub skills: Vec<SkillRow>,
    pub agents: Vec<AgentFound>,
}

impl SetupStatus {
    fn compute(specs: Vec<AgentSpec>) -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let bin = setup::bin_dir(&home);
        let target = cli_target();
        let link = target.as_deref().map(|target| setup::cli_link(&bin, target)).unwrap_or(CliLink::Missing);
        let shell = setup::login_shell();
        let kind = ShellKind::of(&shell);
        let rc = kind.rc_file(&home);
        let rc_has_block = rc.as_deref().is_some_and(setup::rc_has_block);
        let line = kind.path_line(&bin, &home);
        let login_path = setup::login_path(&shell, setup::SHELL_TIMEOUT);
        let on_path = login_path.as_deref().map(|path| setup::path_has(path, &bin));
        let verified = if link == CliLink::Linked && on_path == Some(true) {
            setup::verify_cli(&shell, setup::SHELL_TIMEOUT)
        } else {
            None
        };
        // Agents: on the login shell's PATH, or the stub folder of checks and screenshots.
        let agent_path = std::env::var("LOOMFOX_AGENT_PATH")
            .ok()
            .filter(|path| !path.is_empty())
            .or(login_path)
            .unwrap_or_else(|| std::env::var("PATH").unwrap_or_default());
        let found = catalog::detect(&specs, &agent_path);
        let mut agents: Vec<AgentFound> = specs
            .iter()
            .filter(|spec| spec.builtin && spec.id != "claude-teams")
            .map(|spec| AgentFound {
                id: spec.id.clone(),
                name: spec.name.clone(),
                path: found.get(&spec.command).cloned().flatten(),
                version: None,
            })
            .collect();
        std::thread::scope(|scope| {
            for agent in agents.iter_mut().filter(|agent| agent.path.is_some()) {
                scope.spawn(move || {
                    agent.version = agent.path.as_deref().and_then(|path| catalog::version(path, VERSION_TIMEOUT));
                });
            }
        });
        let skills_home = loomfox_core::skills::home().unwrap_or_else(|| home.clone());
        let installed = |id: &str| agents.iter().any(|agent| agent.id == id && agent.path.is_some());
        let skills =
            agent_skill::applicable(&skills_home, |id| installed(id) || (id == "claude-teams" && installed("claude")))
                .into_iter()
                .map(|target| SkillRow {
                    state: agent_skill::state(&skills_home, target),
                    diff: agent_skill::diff_summary(&skills_home, target),
                    target,
                })
                .collect();
        Self { home, bin, target, link, shell, rc, rc_has_block, line, on_path, verified, skills_home, skills, agents }
    }

    pub fn cli_done(&self) -> bool {
        self.link == CliLink::Linked && self.on_path == Some(true)
    }

    pub fn skills_done(&self) -> bool {
        self.skills.iter().all(|row| matches!(row.state, SkillState::Current | SkillState::Linked))
    }

    /// A skill Loomfox wrote earlier, from another build.
    pub fn skill_update(&self) -> bool {
        self.skills.iter().any(|row| matches!(row.state, SkillState::Outdated(_)))
    }

    fn found(&self) -> impl Iterator<Item = &AgentFound> {
        self.agents.iter().filter(|agent| agent.path.is_some())
    }

    fn recommended(&self) -> &'static str {
        RECOMMENDED.into_iter().find(|id| self.found().any(|agent| agent.id == *id)).unwrap_or("claude")
    }

    fn short(&self, path: &Path) -> String {
        match path.strip_prefix(&self.home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
    }

    fn rc_name(&self) -> String {
        self.rc.as_deref().map(|rc| self.short(rc)).unwrap_or_else(|| "your shell's startup file".into())
    }
}

/// The CLI to link: `LOOMFOX_CLI_TARGET`, else `Contents/Resources/bin/loomfox` in this app's
/// bundle, else the `loomfox` next to a development build.
fn cli_target() -> Option<PathBuf> {
    if let Some(target) = std::env::var_os("LOOMFOX_CLI_TARGET").filter(|target| !target.is_empty()) {
        return Some(PathBuf::from(target));
    }
    let exe = std::env::current_exe().ok()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let dir = exe.parent()?;
    let bundled = dir.parent()?.join("Resources/bin/loomfox");
    if dir.ends_with("Contents/MacOS") && bundled.is_file() {
        return Some(bundled);
    }
    Some(dir.join("loomfox")).filter(|sibling| sibling.is_file())
}

/// Setup writes outside the Loomfox folder. Screenshot builds write only into a home of their own:
/// `HOME` and `LOOMFOX_SKILLS_HOME` the same folder, with `LOOMFOX_BIN_DIR` inside it.
fn writes_allowed() -> Result<(), String> {
    if cfg!(test) {
        return Err("Setup doesn't write in tests.".into());
    }
    if cfg!(feature = "screenshot") {
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let ok = match (var("HOME"), var("LOOMFOX_SKILLS_HOME"), var("LOOMFOX_BIN_DIR")) {
            (Some(home), Some(skills), Some(bin)) => home == skills && bin.starts_with(&home),
            _ => false,
        };
        if !ok {
            return Err("This build only sets up a test home.".into());
        }
    }
    Ok(())
}

/// Whether setup runs at all: always, except screenshot builds without `LOOMFOX_SCREENSHOT_SETUP`
/// (so the other checks never read the user's shell).
fn setup_enabled() -> bool {
    !cfg!(test) && (!cfg!(feature = "screenshot") || std::env::var_os("LOOMFOX_SCREENSHOT_SETUP").is_some())
}

pub(super) struct OnboardingUi {
    pub open: bool,
    pub step: usize,
    pub status: Option<SetupStatus>,
    pub checking: bool,
    pub skip_confirm: bool,
    pub rc_confirm: bool,
    /// The skill folder whose edited copy Replace would overwrite.
    pub replace_confirm: Option<Target>,
    /// The Finish setup card was closed for this run.
    pub card_closed: bool,
    /// Settings shows its Setup page.
    pub settings_page: bool,
    /// What the last action did: (worked, text).
    pub message: Option<(bool, String)>,
    pub copied: bool,
    /// The first check decides whether the flow or the card shows.
    pub first_check: bool,
    /// The flow takes keyboard focus at the next draw (after it opens or a dialog closes).
    pub needs_focus: bool,
    pub company_name: Entity<TextInput>,
    pub focus: FocusHandle,
}

impl OnboardingUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            open: false,
            step: 0,
            status: None,
            checking: false,
            skip_confirm: false,
            rc_confirm: false,
            replace_confirm: None,
            card_closed: false,
            settings_page: false,
            message: None,
            copied: false,
            first_check: true,
            needs_focus: false,
            company_name: cx.new(|cx| TextInput::new(cx).placeholder("Company name")),
            focus: cx.focus_handle(),
        }
    }
}

// State and actions.
impl Shell {
    /// Reads everything setup checks, off the UI thread, then shows what is due: on the first
    /// check, the flow (never set up) or nothing (the card shows itself while something is missing).
    pub(super) fn check_setup(&mut self, cx: &mut Context<Self>) {
        if !setup_enabled() || self.onboarding.checking {
            return;
        }
        self.onboarding.checking = true;
        let specs = if self.agents.specs.is_empty() { catalog::builtins() } else { self.agents.specs.clone() };
        let task = cx.background_executor().spawn(async move { SetupStatus::compute(specs) });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |this, cx| {
                this.onboarding.checking = false;
                this.onboarding.status = Some(status);
                if std::mem::take(&mut this.onboarding.first_check) {
                    this.first_setup_check(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Never set up: the flow, unless Loomfox was in use before setup existed (it remembers how
    /// companies were shown); then, as Orca does for its upgrades, setup counts as done and the
    /// Finish setup card shows whatever is missing.
    fn first_setup_check(&mut self, cx: &mut Context<Self>) {
        if self.projects.state.setup.is_some() {
            return;
        }
        if !self.projects.state.companies.is_empty() {
            self.record_setup("existing", cx);
            return;
        }
        self.onboarding.open = true;
        self.onboarding.step = WELCOME;
        self.onboarding.needs_focus = true;
    }

    fn record_setup(&mut self, outcome: &str, cx: &mut Context<Self>) {
        let skipped = self.projects.state.setup.take().map(|record| record.skipped).unwrap_or_default();
        self.projects.state.setup = Some(SetupRecord { outcome: outcome.into(), skipped });
        self.projects.state.save();
        cx.notify();
    }

    /// Opens the flow at `step` and checks again.
    pub fn open_setup(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(cx);
        self.agent_settings.open = false;
        self.onboarding.open = true;
        self.enter_step(step.min(DONE), window, cx);
        self.onboarding.skip_confirm = false;
        window.focus(&self.onboarding.focus, cx);
        self.check_setup(cx);
        cx.notify();
    }

    /// The first step that still needs something, for Finish setup.
    fn first_missing_step(&self) -> usize {
        match &self.onboarding.status {
            _ if self.companies.is_empty() => WELCOME,
            Some(status) if !status.cli_done() => CLI,
            Some(status) if !status.skills_done() => SKILLS,
            _ => DONE,
        }
    }

    fn step_done(&self, step: usize) -> Option<bool> {
        let status = self.onboarding.status.as_ref();
        match step {
            WELCOME => Some(!self.companies.is_empty()),
            AGENTS => status.map(|status| status.found().next().is_some()),
            WORKER => Some(self.current_company().is_some_and(|company| !company.profiles.is_empty())),
            PROJECT => Some(self.current_company().is_some_and(|company| !company.projects.is_empty())),
            CLI => status.map(|status| status.cli_done() && status.verified.is_some()),
            SKILLS => status.map(SetupStatus::skills_done),
            _ => None,
        }
    }

    fn step_skipped(&self, step: usize) -> bool {
        self.projects.state.setup.as_ref().is_some_and(|record| record.skipped.iter().any(|name| name == STEPS[step]))
    }

    pub(super) fn setup_continue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step = self.onboarding.step;
        if step == DONE {
            self.finish_setup("completed", window, cx);
            return;
        }
        if self.step_done(step) == Some(false) {
            let record = self.projects.state.setup.get_or_insert_with(SetupRecord::default);
            if !record.skipped.iter().any(|name| name == STEPS[step]) {
                record.skipped.push(STEPS[step].into());
            }
        }
        self.enter_step(step + 1, window, cx);
    }

    fn setup_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_step(self.onboarding.step.saturating_sub(1), window, cx);
    }

    /// Goes to `step`; the worker and project steps start from an empty form.
    fn enter_step(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.onboarding.step = step;
        self.onboarding.message = None;
        match step {
            WORKER => self.reset_new_fox(window, cx),
            PROJECT => self.reset_new_project(window, cx),
            _ => {},
        }
        window.focus(&self.onboarding.focus, cx);
        cx.notify();
    }

    /// The worker or project of `step` was just made from the flow: on to the next step.
    pub(super) fn setup_step_made(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding.open && self.onboarding.step == step {
            self.enter_step(step + 1, window, cx);
        }
    }

    fn finish_setup(&mut self, outcome: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.onboarding.open = false;
        self.onboarding.skip_confirm = false;
        // Steps finished since they were passed over aren't skipped any more.
        let done: Vec<&str> =
            (0..DONE).filter(|step| self.step_done(*step) == Some(true)).map(|step| STEPS[step]).collect();
        if let Some(record) = self.projects.state.setup.as_mut() {
            record.skipped.retain(|name| !done.contains(&name.as_str()));
        }
        self.record_setup(outcome, cx);
        self.focus_active(window, cx);
    }

    /// ⌘↵ continues; Escape asks whether to skip setup.
    fn setup_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if self.onboarding.skip_confirm || self.onboarding.rc_confirm || self.onboarding.replace_confirm.is_some() {
            return;
        }
        match keys.key.as_str() {
            "enter" if keys.modifiers.platform && !keys.modifiers.alt && !keys.modifiers.shift => {
                cx.stop_propagation();
                self.setup_continue(window, cx);
            },
            "escape" => {
                cx.stop_propagation();
                self.onboarding.skip_confirm = true;
                cx.notify();
            },
            _ => {},
        }
    }

    /// Makes company `name` in the first globe (one named for this Mac's user when none exists).
    pub(super) fn make_company(&self, name: &str) -> Result<PathBuf, String> {
        let root = self.root.clone().ok_or("No home folder for Loomfox.")?;
        std::fs::create_dir_all(&root).map_err(|error| format!("Could not make {}: {error}", root.display()))?;
        let loomfox = loomfox_core::Loomfox::open(&root).map_err(|error| error.to_string())?;
        let globe = match loomfox.globes().into_iter().next() {
            Some(globe) => globe.path,
            None => {
                let user = std::env::var("USER").unwrap_or_default();
                let account: String = user
                    .chars()
                    .map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '_' })
                    .collect();
                root.join("globes").join(if account.is_empty() { "me".into() } else { account })
            },
        };
        loomfox_core::project::create_company(&globe, name)
    }

    fn create_company(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.onboarding.company_name.read(cx).text().to_string();
        let result = self.make_company(&name);
        match result {
            Ok(path) => {
                let companies = crate::data::load(self.root.clone());
                let git = crate::data::statuses(&companies);
                self.apply(companies, git, cx);
                if let Some(ix) = self.companies.iter().position(|company| company.path == path) {
                    self.select_company(ix, window, cx);
                }
                self.onboarding.message = Some((true, format!("Made {name}.")));
                self.setup_continue(window, cx);
            },
            Err(error) => self.onboarding.message = Some((false, error)),
        }
        cx.notify();
    }

    fn install_cli(&mut self, cx: &mut Context<Self>) {
        let Some(status) = self.onboarding.status.clone() else { return };
        let result = writes_allowed().and_then(|()| {
            let target = status.target.clone().ok_or("This build has no loomfox command to link.")?;
            setup::link_cli(&status.bin, &target)
        });
        self.onboarding.message = Some(match result {
            Ok(link) => (true, format!("Linked {}.", status.short(&link))),
            Err(error) => (false, error),
        });
        self.check_setup(cx);
        cx.notify();
    }

    fn add_rc_line(&mut self, cx: &mut Context<Self>) {
        self.onboarding.rc_confirm = false;
        self.onboarding.needs_focus = true;
        let Some(status) = self.onboarding.status.clone() else { return };
        let result = writes_allowed().and_then(|()| {
            let rc = status.rc.clone().ok_or("Your shell isn't zsh, bash or fish; add the line by hand.")?;
            setup::add_rc_block(&rc, &status.line)
        });
        self.onboarding.message = Some(match result {
            Ok(true) => (true, format!("Added the line to {}. New Terminal windows have it.", status.rc_name())),
            Ok(false) => (true, format!("{} already has it.", status.rc_name())),
            Err(error) => (false, error),
        });
        self.check_setup(cx);
        cx.notify();
    }

    fn copy_path_line(&mut self, cx: &mut Context<Self>) {
        let Some(status) = &self.onboarding.status else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(status.line.clone()));
        self.onboarding.copied = true;
        cx.notify();
    }

    /// Installs or updates the skill in every folder that needs it; an edited copy only through
    /// `replace` (after its confirm).
    fn install_skills(&mut self, replace: Option<Target>, cx: &mut Context<Self>) {
        self.onboarding.replace_confirm = None;
        self.onboarding.needs_focus = true;
        let Some(status) = self.onboarding.status.clone() else { return };
        let mut written = Vec::new();
        let mut failed = Vec::new();
        for row in &status.skills {
            let wanted = match &row.state {
                SkillState::Missing | SkillState::Outdated(_) => replace.is_none() || replace == Some(row.target),
                SkillState::Edited => replace == Some(row.target),
                SkillState::Current | SkillState::Linked => false,
            };
            if !wanted {
                continue;
            }
            match writes_allowed()
                .and_then(|()| agent_skill::install(&status.skills_home, row.target, replace == Some(row.target)))
            {
                Ok(file) => written.push(status.short(&file)),
                Err(error) => failed.push(error),
            }
        }
        self.onboarding.message = match (written.is_empty(), failed.is_empty()) {
            (_, false) => Some((false, failed.join(" "))),
            (false, true) => Some((true, format!("Wrote {}.", written.join(", ")))),
            (true, true) => None,
        };
        self.check_setup(cx);
        cx.notify();
    }

    pub(super) fn open_docs(&mut self, url: &'static str, cx: &mut Context<Self>) {
        // Checks never open the browser.
        if !cfg!(feature = "screenshot") {
            let _ = std::process::Command::new("open").arg(url).spawn();
        }
        self.onboarding.message = Some((true, format!("Opened {url} in your browser.")));
        cx.notify();
    }

    /// Done › Try it: Claude Code in the selected row, asked to use the CLI.
    fn try_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(mut spec), Some(path)) = (self.agent("claude"), self.selected.clone()) else { return };
        spec.args.push(TRY_PROMPT.into());
        self.finish_setup("completed", window, cx);
        self.start_agent(spec, None, path, window, cx);
    }

    fn can_try(&self) -> bool {
        self.selected.is_some()
            && self.onboarding.status.as_ref().is_some_and(|status| status.found().any(|agent| agent.id == "claude"))
    }
}

// Drawing.
impl Shell {
    /// The full-window flow, over everything.
    pub(super) fn setup_overlay(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.onboarding.open {
            return None;
        }
        let step = self.onboarding.step;
        let (title, line) = match step {
            WELCOME if self.companies.is_empty() => {
                ("Name your company", "Loomfox keeps your projects, workers and agents together under a company.")
            },
            WELCOME => ("Your company", "Loomfox found your company. You can add more later."),
            AGENTS => ("Your agents", "The agents installed on this Mac. Loomfox starts them in your projects."),
            WORKER => ("Hire your first worker", "A worker takes tasks with the agent you choose. It reports to you."),
            PROJECT => ("Add your first project", "Where tasks run: a repository to work on, or a plain folder."),
            CLI => ("The loomfox command", "Agents and Terminal use it to list projects, start tasks and read status."),
            SKILLS => ("The Loomfox skill", "Teaches your agents how to use the loomfox command."),
            _ => ("You're set up", "You can change any of this later in Settings › Setup."),
        };
        let body = match step {
            WELCOME => self.welcome_body(theme, cx),
            AGENTS => self.agents_body(theme, cx),
            WORKER => self.first_worker_body(theme, cx),
            PROJECT => self.first_project_body(theme, cx),
            CLI => self.cli_body(theme, cx),
            SKILLS => self.skills_body(theme, cx),
            _ => self.done_body(theme, cx),
        };
        let message = self.onboarding.message.clone().map(|(ok, text)| {
            div()
                .text_xs()
                .text_color(if ok { theme.muted_foreground } else { theme.destructive })
                .child(text)
                .into_any_element()
        });
        let column = div()
            .w(px(580.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(self.progress_marks(theme, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(step == WELCOME, |this| {
                        this.child(div().text_sm().text_color(brand::apricot()).child("Welcome to Loomfox"))
                    })
                    .child(div().text_size(px(24.0)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(line))
                    .children(self.step_pill(step, theme)),
            )
            .child(body)
            .children(message);
        Some(
            div()
                .id("setup-overlay")
                .track_focus(&self.onboarding.focus)
                .capture_key_down(cx.listener(Self::setup_key))
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .bg(theme.background)
                .occlude()
                .child(div().flex_1().min_h_0().flex().justify_center().pt(px(72.0)).child(column))
                .child(self.setup_footer(theme, cx))
                .child(self.skip_dialog(cx))
                .child(self.rc_dialog(theme, cx))
                .child(self.replace_dialog(theme, cx))
                .into_any_element(),
        )
    }

    /// One mark per step, the current one wider; done steps darker. Clicking one goes there.
    fn progress_marks(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let step = self.onboarding.step;
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-dot-", &bounds))
                    .children((0..STEPS.len()).map(|ix| {
                        let color = if ix == step {
                            brand::apricot()
                        } else if ix < step || self.step_done(ix) == Some(true) {
                            theme.muted_foreground
                        } else {
                            theme.border
                        };
                        div()
                            .id(("setup-dot", ix))
                            .h(px(6.0))
                            .w(px(if ix == step { 28.0 } else { 14.0 }))
                            .rounded_full()
                            .bg(color)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| this.enter_step(ix, window, cx)))
                    })),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                "{} of {} · {}",
                step + 1,
                STEPS.len(),
                STEPS[step]
            )))
    }

    /// ✓ Done / Needs action / Skipped, with why.
    fn step_pill(&self, step: usize, theme: &Theme) -> Option<Div> {
        let done = self.step_done(step)?;
        let status = self.onboarding.status.as_ref();
        let (glyph, color, label): (&[u8], Hsla, String) = if done {
            (CHECK, brand::success(), "Done".into())
        } else if self.onboarding.checking && status.is_none() {
            (CIRCLE_DASHED, theme.muted_foreground, "Checking…".into())
        } else {
            let reason = match step {
                WELCOME => "No company yet".to_string(),
                AGENTS => "No agent found on your PATH".to_string(),
                WORKER => "No worker yet".to_string(),
                PROJECT => "No project yet".to_string(),
                CLI => match status {
                    Some(status) if status.link != CliLink::Linked => "The command isn't linked".into(),
                    Some(status) if status.on_path == Some(false) => {
                        format!("{} isn't on your PATH", status.short(&status.bin))
                    },
                    Some(status) if status.on_path.is_none() => "Your shell didn't answer".into(),
                    _ => "Not checked in a new shell yet".into(),
                },
                _ => match status {
                    Some(status) if status.skill_update() => "An update is ready".into(),
                    _ => "Not installed for every agent".into(),
                },
            };
            let skipped = if self.step_skipped(step) { "Skipped · " } else { "Needs action · " };
            (CIRCLE_ALERT, brand::apricot(), format!("{skipped}{reason}"))
        };
        Some(
            div()
                .mt_1()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_xs()
                .text_color(color)
                .child(icon(glyph).size(px(13.0)).text_color(color))
                .child(label),
        )
    }

    fn welcome_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.companies.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_xs().text_color(theme.muted_foreground).child("Company name"))
                .child(
                    div().flex().gap_2().child(div().flex_1().child(self.onboarding.company_name.clone())).child(
                        probed(
                            "setup-create-company",
                            Button::new("setup-create-company", "Create company")
                                .on_click(cx.listener(|this, _, window, cx| this.create_company(window, cx))),
                        ),
                    ),
                )
                .into_any_element();
        }
        let current = self.company;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-company-", &bounds))
            .children(self.companies.iter().enumerate().map(|(ix, company)| {
                let selected = ix == current;
                let projects = company.code_projects().count();
                let foxes = company.foxes.len();
                div()
                    .id(("setup-company", ix))
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(if selected { brand::apricot() } else { theme.border })
                    .cursor_pointer()
                    .hover(|style| style.bg(brand::panel_raised()))
                    .on_click(cx.listener(move |this, _, window, cx| this.select_company(ix, window, cx)))
                    .child(
                        div()
                            .size(px(32.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.0))
                            .bg(brand::panel_raised())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(company.initials.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().font_weight(FontWeight::MEDIUM).child(company.name.clone()))
                            .child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                                "{projects} project{} · {foxes} worker{}",
                                if projects == 1 { "" } else { "s" },
                                if foxes == 1 { "" } else { "s" }
                            ))),
                    )
                    .when(selected, |this| this.child(icon(CHECK).size(px(16.0)).text_color(brand::apricot())))
            }))
            .into_any_element()
    }

    fn agents_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(status) = &self.onboarding.status else { return checking(theme) };
        let recommended = status.recommended();
        let (found, missing): (Vec<&AgentFound>, Vec<&AgentFound>) =
            status.agents.iter().partition(|agent| agent.path.is_some());
        let row = |agent: &AgentFound, cx: &mut Context<Self>| {
            let installed = agent.path.is_some();
            let detail = match (&agent.path, &agent.version) {
                (Some(path), Some(version)) => format!("{version} · {}", status.short(path)),
                (Some(path), None) => status.short(path),
                (None, _) => "Not installed".into(),
            };
            let docs = catalog::docs_url(&agent.id);
            let probe = format!("setup-agent-{}", agent.id);
            div()
                .flex()
                .items_center()
                .gap_3()
                .py(px(7.0))
                .border_b_1()
                .border_color(theme.border)
                .on_children_prepainted(move |bounds, _, _| crate::probe::record_all(&probe, &bounds))
                .child(agent_mark(&agent.id, &agent.name, 22.0).when(!installed, |this| this.opacity(0.55)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().font_weight(FontWeight::MEDIUM).child(agent.name.clone()))
                                .when(agent.id == recommended, |this| {
                                    this.child(
                                        div()
                                            .px(px(6.0))
                                            .rounded(px(4.0))
                                            .bg(brand::panel_raised())
                                            .text_xs()
                                            .text_color(brand::apricot())
                                            .child("Recommended"),
                                    )
                                }),
                        )
                        .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(detail)),
                )
                .when(installed, |this| this.child(icon(CHECK).size(px(15.0)).text_color(brand::success())))
                .when_some(docs.filter(|_| !installed), |this, url| {
                    this.child(probed(
                        format!("setup-docs-{}", agent.id),
                        Button::new(SharedString::from(format!("setup-docs-{}", agent.id)), "How to install")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .trailing(icon(EXTERNAL_LINK).size(px(12.0)).text_color(theme.muted_foreground))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_docs(url, cx))),
                    ))
                })
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if found.is_empty() {
            rows.push(
                div()
                    .pb_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(
                        "No agents found on your PATH yet. Install one, then come back; you can also continue without.",
                    )
                    .into_any_element(),
            );
        }
        rows.extend(found.iter().map(|agent| row(agent, cx)));
        if !missing.is_empty() {
            rows.push(
                div()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Not installed")
                    .into_any_element(),
            );
            rows.extend(missing.iter().map(|agent| row(agent, cx)));
        }
        crate::ui::scroll_area::ScrollArea::new("setup-agents")
            .max_h(px(420.0))
            .child(div().pr_4().flex().flex_col().children(rows))
            .into_any_element()
    }

    fn cli_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(status) = &self.onboarding.status else { return checking(theme) };
        let link = status.short(&status.bin.join("loomfox"));
        // 1. The link.
        let (done, text, action): (bool, String, Option<AnyElement>) = match &status.link {
            CliLink::Linked => (true, format!("{link} links to this app's command."), None),
            CliLink::Blocked => (
                false,
                format!("{link} is a file of your own, so Loomfox leaves it. Remove it to use Loomfox's command."),
                None,
            ),
            other => {
                let (text, label) = match other {
                    CliLink::Stale(to) => {
                        (format!("{link} links to an older Loomfox ({}).", status.short(to)), "Repair command")
                    },
                    _ => (
                        format!("Links {link} to the command inside Loomfox, so updates carry it along."),
                        "Install command",
                    ),
                };
                let button = probed(
                    "setup-install-cli",
                    Button::new("setup-install-cli", label)
                        .disabled(status.target.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.install_cli(cx)))
                        .into_any_element(),
                );
                (false, text, Some(button))
            },
        };
        let mut items = vec![check_row("Command", done, text, action, theme)];
        // 2. The PATH, as the login shell has it.
        let shell =
            Path::new(&status.shell).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        let bin = status.short(&status.bin);
        match status.on_path {
            Some(true) => items.push(check_row("PATH", true, format!("{bin} is on {shell}'s PATH."), None, theme)),
            None => items.push(check_row(
                "PATH",
                false,
                format!("{shell} didn't answer within {} seconds.", setup::SHELL_TIMEOUT.as_secs()),
                None,
                theme,
            )),
            Some(false) => {
                let rc = status.rc_name();
                let add = status.rc.is_some().then(|| {
                    probed(
                        "setup-add-rc",
                        Button::new("setup-add-rc", SharedString::from(format!("Add to {rc}")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.onboarding.rc_confirm = true;
                                cx.notify();
                            }))
                            .into_any_element(),
                    )
                });
                items.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(check_row(
                            "PATH",
                            false,
                            if status.rc_has_block {
                                format!("{rc} has Loomfox's line, but {shell} doesn't see {bin} yet.")
                            } else {
                                format!("{bin} isn't on {shell}'s PATH. Add this line to {rc}:")
                            },
                            None,
                            theme,
                        ))
                        .child(
                            div()
                                .ml(px(28.0))
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(code_line(&status.line, self.mono.clone(), theme))
                                .child(probed(
                                    "setup-copy-line",
                                    Button::new(
                                        "setup-copy-line",
                                        if self.onboarding.copied { "Copied" } else { "Copy line" },
                                    )
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .leading(icon(COPY).size(px(13.0)).text_color(theme.muted_foreground))
                                    .on_click(cx.listener(|this, _, _, cx| this.copy_path_line(cx))),
                                ))
                                .children(add.filter(|_| !status.rc_has_block)),
                        )
                        .into_any_element(),
                );
            },
        }
        // 3. A new shell runs it.
        let verified = match &status.verified {
            Some(verified) => check_row(
                "Check",
                true,
                format!("loomfox status: Loomfox {} at {}.", verified.version, status.short(&verified.path)),
                None,
                theme,
            ),
            None => check_row(
                "Check",
                false,
                if status.cli_done() {
                    "A new shell couldn't run loomfox status.".into()
                } else {
                    "Runs loomfox status in a new shell once the steps above are done.".into()
                },
                None,
                theme,
            ),
        };
        items.push(verified);
        items.push(
            div()
                .ml(px(28.0))
                .child(probed(
                    "setup-recheck",
                    Button::new("setup-recheck", if self.onboarding.checking { "Checking…" } else { "Check again" })
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .leading(icon(TERMINAL).size(px(13.0)).text_color(theme.muted_foreground))
                        .on_click(cx.listener(|this, _, _, cx| this.check_setup(cx))),
                ))
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-cli-row-", &bounds))
            .children(items)
            .into_any_element()
    }

    fn skills_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(status) = &self.onboarding.status else { return checking(theme) };
        let version = agent_skill::version();
        let needs_install =
            status.skills.iter().any(|row| matches!(row.state, SkillState::Missing | SkillState::Outdated(_)));
        let rows = status.skills.iter().map(|row| {
            let file = status.short(&row.target.file(&status.skills_home));
            let (done, text) = match &row.state {
                SkillState::Missing => (false, "Not installed".to_string()),
                SkillState::Current => (true, format!("Installed · {version}")),
                SkillState::Outdated(old) => (false, format!("Update ready · {old} → {version}")),
                SkillState::Edited => {
                    let (theirs, ours) = row.diff.unwrap_or_default();
                    (false, format!("Edited by you · {theirs} lines of yours, {ours} of this version's differ"))
                },
                SkillState::Linked => (true, "A link managed elsewhere; Loomfox leaves it".to_string()),
            };
            let action = matches!(row.state, SkillState::Edited).then(|| {
                let target = row.target;
                probed(
                    format!("setup-replace-{}", target.id),
                    Button::new(SharedString::from(format!("setup-replace-{}", target.id)), "Replace…")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.onboarding.replace_confirm = Some(target);
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            });
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(check_row(row.target.name, done, text, action, theme))
                .child(div().ml(px(28.0)).child(code_line(&file, self.mono.clone(), theme)))
                .into_any_element()
        });
        let label = if status.skill_update() { "Update skill" } else { "Install skill" };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-skill-row-", &bounds))
            .children(rows)
            .when(needs_install, |this| {
                this.child(
                    div().child(probed(
                        "setup-install-skills",
                        Button::new("setup-install-skills", label)
                            .on_click(cx.listener(|this, _, _, cx| this.install_skills(None, cx))),
                    )),
                )
            })
            .into_any_element()
    }

    fn done_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let summary = (0..DONE).map(|step| {
            let done = self.step_done(step).unwrap_or(false);
            let text = match step {
                WELCOME => {
                    self.current_company().map(|company| company.name.clone()).unwrap_or_else(|| "No company".into())
                },
                AGENTS => {
                    let names: Vec<String> = self
                        .onboarding
                        .status
                        .iter()
                        .flat_map(|status| status.found().map(|agent| agent.name.clone()))
                        .collect();
                    if names.is_empty() { "None found".into() } else { names.join(", ") }
                },
                WORKER | PROJECT if done => {
                    let company = self.current_company();
                    let names: Vec<String> = if step == WORKER {
                        company.map(|c| c.profiles.iter().map(|fox| fox.name.clone()).collect()).unwrap_or_default()
                    } else {
                        company.map(|c| c.projects.iter().map(|p| p.name.clone()).collect()).unwrap_or_default()
                    };
                    names.join(", ")
                },
                CLI if done => "loomfox is on your PATH".into(),
                SKILLS if done => "Installed for your agents".into(),
                _ if self.step_skipped(step) => "Skipped".into(),
                _ => "Needs action".into(),
            };
            check_row(STEPS[step], done, text, None, theme)
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(summary)
            .when(self.can_try(), |this| {
                this.child(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(probed(
                            "setup-try",
                            Button::new("setup-try", "Try it")
                                .variant(ButtonVariant::Outline)
                                .leading(icon(TERMINAL).size(px(14.0)).text_color(theme.muted_foreground))
                                .on_click(cx.listener(|this, _, window, cx| this.try_it(window, cx))),
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("Opens Claude Code with “{TRY_PROMPT}”.")),
                        ),
                )
            })
            .into_any_element()
    }

    /// Set up later · Back · Continue (⌘↵).
    fn setup_footer(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let step = self.onboarding.step;
        let primary = if step == DONE { "Open Loomfox" } else { "Continue" };
        div()
            .flex_none()
            .h(px(64.0))
            .px_6()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(theme.border)
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-footer-", &bounds))
            .child(div().flex_1().flex().when(step != DONE, |this| {
                this.child(probed(
                    "setup-later",
                    Button::new("setup-later", "Set up later")
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(|this, _, window, cx| this.finish_setup("completed", window, cx))),
                ))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(step > 0, |this| {
                        this.child(probed(
                            "setup-back",
                            Button::new("setup-back", "Back")
                                .variant(ButtonVariant::Outline)
                                .leading(icon(ARROW_LEFT).size(px(14.0)).text_color(theme.muted_foreground))
                                .on_click(cx.listener(|this, _, window, cx| this.setup_back(window, cx))),
                        ))
                    })
                    .child(probed(
                        "setup-continue",
                        Button::new("setup-continue", primary)
                            .trailing(div().text_xs().opacity(0.7).child("⌘↵"))
                            .on_click(cx.listener(|this, _, window, cx| this.setup_continue(window, cx))),
                    )),
            )
    }

    fn skip_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        Dialog::new("setup-skip", self.onboarding.skip_confirm)
            .width(px(380.0))
            .title("Skip setup?")
            .description("It won't take long. You can finish it any time from Settings › Setup.")
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.onboarding.skip_confirm = *open;
                cx.notify();
            }))
            .footer(
                div()
                    .flex()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-skip-", &bounds))
                    .child(
                        Button::new("setup-skip-yes", "Skip")
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|this, _, window, cx| this.finish_setup("skipped", window, cx))),
                    )
                    .child(Button::new("setup-skip-no", "No, keep going").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.onboarding.skip_confirm = false;
                            window.focus(&this.onboarding.focus, cx);
                            cx.notify();
                        },
                    ))),
            )
            .into_any_element()
    }

    fn rc_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let status = self.onboarding.status.as_ref();
        let rc = status.map(SetupStatus::rc_name).unwrap_or_default();
        let line = status.map(|status| status.line.clone()).unwrap_or_default();
        Dialog::new("setup-rc", self.onboarding.rc_confirm)
            .width(px(480.0))
            .title(format!("Add to {rc}?"))
            .description("Loomfox adds these two lines at the end, once. New Terminal windows will find loomfox.")
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.onboarding.rc_confirm = *open;
                this.onboarding.needs_focus = !*open;
                cx.notify();
            }))
            .child(code_line(&format!("{}\n{line}", setup::RC_MARK), self.mono.clone(), theme))
            .footer(
                div()
                    .flex()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-rc-", &bounds))
                    .child(Button::new("setup-rc-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.onboarding.rc_confirm = false;
                            this.onboarding.needs_focus = true;
                            cx.notify();
                        }),
                    ))
                    .child(
                        Button::new("setup-rc-add", "Add line")
                            .on_click(cx.listener(|this, _, _, cx| this.add_rc_line(cx))),
                    ),
            )
            .into_any_element()
    }

    fn replace_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let target = self.onboarding.replace_confirm;
        let status = self.onboarding.status.as_ref();
        let row = target.and_then(|target| status?.skills.iter().find(|row| row.target == target));
        let (theirs, ours) = row.and_then(|row| row.diff).unwrap_or_default();
        let file = match (target, status) {
            (Some(target), Some(status)) => status.short(&target.file(&status.skills_home)),
            _ => String::new(),
        };
        Dialog::new("setup-replace", target.is_some())
            .width(px(460.0))
            .title("Replace your edited skill?")
            .description(format!("{file} was changed after Loomfox wrote it."))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.onboarding.replace_confirm = None;
                    this.onboarding.needs_focus = true;
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_sm()
                    .child(format!(
                        "{theirs} line{} only in your copy will be lost.",
                        if theirs == 1 { "" } else { "s" }
                    ))
                    .child(div().text_color(theme.muted_foreground).child(format!(
                        "{ours} line{} of Loomfox {} will be added.",
                        if ours == 1 { "" } else { "s" },
                        agent_skill::version()
                    ))),
            )
            .footer(
                div()
                    .flex()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-replace-", &bounds))
                    .child(Button::new("setup-replace-keep", "Keep mine").variant(ButtonVariant::Outline).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.onboarding.replace_confirm = None;
                            this.onboarding.needs_focus = true;
                            this.onboarding.needs_focus = true;
                            cx.notify();
                        }),
                    ))
                    .child(Button::new("setup-replace-yes", "Replace").variant(ButtonVariant::Destructive).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let target = this.onboarding.replace_confirm;
                            this.install_skills(target, cx);
                        }),
                    )),
            )
            .into_any_element()
    }

    /// What is still missing, after setup was finished or skipped.
    fn missing_lines(&self) -> Vec<String> {
        let Some(status) = &self.onboarding.status else { return Vec::new() };
        let mut lines = Vec::new();
        if !status.cli_done() {
            lines.push(match status.link {
                CliLink::Linked => format!("{} isn't on your PATH yet.", status.short(&status.bin)),
                _ => "The loomfox command isn't installed.".into(),
            });
        }
        for row in &status.skills {
            match &row.state {
                SkillState::Missing => {
                    lines.push(format!("The Loomfox skill isn't installed for {}.", row.target.name))
                },
                SkillState::Outdated(_) => {
                    lines.push(format!("The Loomfox skill for {} has an update.", row.target.name))
                },
                SkillState::Edited => {
                    lines.push(format!("Your edited skill for {} differs from this version.", row.target.name))
                },
                _ => {},
            }
        }
        lines
    }

    /// All that is missing is a newer skill: the nudge says "Update Loomfox skill".
    fn update_only(&self) -> bool {
        self.onboarding.status.as_ref().is_some_and(|status| {
            status.cli_done()
                && status.skill_update()
                && status.skills.iter().all(|row| !matches!(row.state, SkillState::Missing | SkillState::Edited))
        })
    }

    fn nudge_wanted(&self) -> bool {
        setup_enabled()
            && !self.onboarding.open
            && self.projects.state.setup.is_some()
            && !self.missing_lines().is_empty()
    }

    /// The Finish setup card, bottom left, until closed for this run.
    pub(super) fn setup_card(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.nudge_wanted() || self.onboarding.card_closed {
            return None;
        }
        let update_only = self.update_only();
        let title = if update_only { "Update Loomfox skill" } else { "Finish setup" };
        let button = if update_only { "Update skill" } else { "Finish setup" };
        Some(
            div()
                .on_children_prepainted(|bounds, _, _| crate::probe::record_all("setup-card-", &bounds))
                .id("setup-card")
                .absolute()
                .left(px(12.0))
                .bottom(px(44.0))
                .w(px(320.0))
                .p_4()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .rounded(px(12.0))
                .bg(brand::panel_raised())
                .border_1()
                .border_color(theme.border)
                .shadow_md()
                .occlude()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .id("setup-card-close")
                                .size(px(20.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .hover(|style| style.bg(theme.secondary))
                                .child(icon(X).size(px(14.0)).text_color(theme.muted_foreground))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.onboarding.card_closed = true;
                                    cx.notify();
                                })),
                        ),
                )
                .children(
                    self.missing_lines()
                        .into_iter()
                        .map(|line| div().text_sm().text_color(theme.muted_foreground).child(line)),
                )
                .child(Button::new("setup-card-finish", button).full_width().on_click(cx.listener(
                    move |this, _, window, cx| {
                        if update_only {
                            this.open_setup(SKILLS, window, cx);
                            this.install_skills(None, cx);
                        } else {
                            let step = this.first_missing_step();
                            this.open_setup(step, window, cx);
                        }
                    },
                )))
                .into_any_element(),
        )
    }

    /// "Setup incomplete · Finish" (or "Update Loomfox skill") in the footer.
    pub(super) fn setup_chip(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.nudge_wanted() {
            return None;
        }
        let update = self.update_only();
        let label = if update { "Update Loomfox skill" } else { "Setup incomplete · Finish" };
        Some(
            div()
                .on_children_prepainted(|bounds, _, _| {
                    if let Some(bounds) = bounds.first() {
                        crate::probe::record("setup-chip", *bounds);
                    }
                })
                .id("setup-chip")
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .h(px(22.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|style| style.bg(brand::panel_raised()))
                .child(icon(CIRCLE_ALERT).size(px(12.0)).text_color(brand::apricot()))
                .child(div().text_color(theme.foreground).child(label))
                .on_click(cx.listener(|this, _, window, cx| {
                    let step = this.first_missing_step();
                    this.open_setup(step, window, cx);
                }))
                .into_any_element(),
        )
    }

    /// Settings › Setup: each step's state, and a way into it.
    pub(super) fn setup_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(status) = &self.onboarding.status else { return checking(theme) };
        let open = |id: &'static str, label: &'static str, step: usize, cx: &mut Context<Self>| {
            probed(
                id,
                Button::new(id, label)
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |this, _, window, cx| this.open_setup(step, window, cx))),
            )
        };
        let company =
            self.current_company().map(|company| company.name.clone()).unwrap_or_else(|| "No company yet".into());
        let agents: Vec<String> = status
            .found()
            .map(|agent| match &agent.version {
                Some(version) => format!("{} {version}", agent.name),
                None => agent.name.clone(),
            })
            .collect();
        let cli = match (&status.verified, status.cli_done()) {
            (Some(verified), _) => format!("Loomfox {} at {}", verified.version, status.short(&verified.path)),
            (None, true) => "Linked and on your PATH".into(),
            (None, false) => self.missing_lines().first().cloned().unwrap_or_default(),
        };
        let skills: Vec<String> =
            status.skills.iter().map(|row| format!("{}: {}", row.target.name, row.state.label())).collect();
        let rows = vec![
            check_row(
                "Company",
                !self.companies.is_empty(),
                company,
                Some(open("settings-setup-company", "Change", WELCOME, cx)),
                theme,
            ),
            check_row(
                "Agents",
                !agents.is_empty(),
                if agents.is_empty() { "None found on your PATH".into() } else { agents.join(", ") },
                Some(open("settings-setup-agents", "Review", AGENTS, cx)),
                theme,
            ),
            check_row(
                "Command line",
                status.cli_done(),
                cli,
                (!status.cli_done()).then(|| open("settings-setup-cli", "Set up", CLI, cx)),
                theme,
            ),
            check_row(
                "Skills",
                status.skills_done(),
                skills.join(" · "),
                (!status.skills_done()).then(|| {
                    open("settings-setup-skills", if status.skill_update() { "Update" } else { "Install" }, SKILLS, cx)
                }),
                theme,
            ),
        ];
        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("settings-setup-row-", &bounds))
            .children(rows)
            .child(
                div().pt_1().child(probed(
                    "settings-setup-again",
                    Button::new("settings-setup-again", "Run setup again")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, window, cx| this.open_setup(WELCOME, window, cx))),
                )),
            )
            .into_any_element()
    }
}

/// `element`, recorded as `name` for the click checks.
pub(super) fn probed(name: impl Into<String>, element: impl IntoElement) -> AnyElement {
    let name = name.into();
    div()
        .flex()
        .on_children_prepainted(move |bounds, _, _| {
            if let Some(bounds) = bounds.first() {
                crate::probe::record(name.clone(), *bounds);
            }
        })
        .child(element)
        .into_any_element()
}

fn checking(theme: &Theme) -> AnyElement {
    div().text_sm().text_color(theme.muted_foreground).child("Checking…").into_any_element()
}

/// ✓ or ! · label · text · an optional action at the end.
fn check_row(label: &str, done: bool, text: String, action: Option<AnyElement>, theme: &Theme) -> AnyElement {
    let (glyph, color): (&[u8], Hsla) = if done { (CHECK, brand::success()) } else { (CIRCLE_ALERT, brand::apricot()) };
    div()
        .flex()
        .items_start()
        .gap_3()
        .child(div().pt(px(2.0)).child(icon(glyph).size(px(16.0)).text_color(color)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::MEDIUM).child(label.to_string()))
                .child(div().text_sm().text_color(theme.muted_foreground).child(text)),
        )
        .children(action)
        .into_any_element()
}

fn code_line(text: &str, mono: SharedString, theme: &Theme) -> Div {
    div()
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .bg(brand::panel_raised())
        .border_1()
        .border_color(theme.border)
        .font_family(mono)
        .text_xs()
        .flex()
        .flex_col()
        .children(text.lines().map(|line| div().child(line.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_never_runs_or_writes_in_tests() {
        assert!(!setup_enabled());
        assert!(writes_allowed().is_err());
    }
}
