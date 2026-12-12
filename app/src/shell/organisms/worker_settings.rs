//! Settings › a worker: who it is (portrait, name, role, manager, instructions), the agent and
//! model it runs, its skills and connectors, its memory, its budget and what it asks before,
//! and Pause or Remove. Every change saves as it is made. Also Settings › Connectors (the
//! company's MCP servers), Settings › Skills library and Settings › You.

use crate::shell::pages::bot_page::ACCESS_LEVELS;
use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, Div, Entity, FontWeight, Pixels, ScrollHandle, SharedString, Window, div, img, point,
    prelude::*, px,
};
use loomfox_agents::catalog::AgentSpec;
use loomfox_core::browser::{self, ACTIONS, Policy};
use loomfox_core::fox::{self, GOD};
use loomfox_core::skills::{self, LevelSkill, Mode};
use loomfox_core::worker::{self, ASK_BEFORE, Connector, Server};

use crate::shell::Shell;
use crate::shell::pages::onboarding::probed;
use crate::shell::molecules::portraits::{Choice, Picker, SAMPLES, sample_image};
use crate::shell::pages::settings_page::SettingsSection;
use crate::tokens::brand;
use crate::data::FoxView;
use crate::tokens::icons::{CHEVRON_DOWN, icon};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::input::TextInput;
use crate::ui::popover::Side;
use crate::ui::switch::Switch;
use crate::ui::textarea::Textarea;
use crate::ui::tooltip::Tooltip;

/// The worker page's sections, in order, as its jump tabs name them.
pub(in crate::shell) const SECTIONS: [&str; 8] = ["Identity", "Agent", "Skills", "Connectors", "Memory", "Budget", "Browser", "Remove"];

/// Models offered for an agent, from its catalog entry: `""` is the agent's own default. Empty
/// for one whose models are typed in, or that can't be given one ([`model_typed`]).
pub(in crate::shell) fn models(spec: Option<&AgentSpec>) -> &'static [(&'static str, &'static str)] {
    spec.map_or(&[], |spec| spec.caps.models)
}

/// Claude Code's settings file under `home` ([`loomfox_core::agents::claude_home`]), as shown:
/// `~/…` when it is under `home`.
fn settings_shown(home: &std::path::Path) -> String {
    let file = loomfox_core::agents::claude_home(home).join("settings.json");
    match file.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => file.display().to_string(),
    }
}

/// The agent takes a model (a flag for it) but lists none: the model is typed in.
pub(in crate::shell) fn model_typed(spec: Option<&AgentSpec>) -> bool {
    spec.is_some_and(|spec| spec.caps.model_flag.is_some() && spec.caps.models.is_empty())
}

/// Skills a role usually wants, by a word in the role.
pub(in crate::shell) fn suggested(role: &str) -> &'static [&'static str] {
    let role = role.to_lowercase();
    if role.contains("back") || role.contains("engineer") || role.contains("developer") {
        &["tdd", "diagnosing-bugs", "code-review"]
    } else if role.contains("front") || role.contains("design") {
        &["frontend-design", "make-interfaces-feel-better"]
    } else if role.contains("writ") || role.contains("copy") {
        &["documentation", "writing-for-agents"]
    } else if role.contains("research") {
        &["research", "deep-research"]
    } else {
        &[]
    }
}

pub(in crate::shell) struct WorkerSettingsUi {
    /// Which of these pages Settings shows, when it shows one.
    pub page: Option<SettingsSection>,
    /// The worker shown (an id), when Settings shows a worker.
    pub worker: String,
    pub name: Entity<TextInput>,
    pub role: Entity<TextInput>,
    /// The model, for an agent whose models are typed in ([`model_typed`]).
    pub model: Entity<TextInput>,
    pub instructions: Entity<TextInput>,
    /// Its SOUL.md. Saved when it loses focus, unless it holds a generated draft (Save does).
    pub soul: Entity<TextInput>,
    /// The editor shown for a worker with no soul yet ("Write one").
    pub soul_open: bool,
    /// A generated soul in the editor, not saved yet: who wrote it.
    pub soul_draft: Option<String>,
    /// Generate is waiting on its agent: who.
    pub soul_busy: Option<String>,
    /// Bumped by each Generate and each worker loaded: an older reply is dropped.
    pub soul_run: u64,
    pub monthly: Entity<TextInput>,
    pub per_task: Entity<TextInput>,
    /// "Add a custom MCP server…": its name and its command or URL.
    pub mcp_name: Entity<TextInput>,
    pub mcp_target: Entity<TextInput>,
    pub adding: bool,
    /// Companies' Connectors page: the Add MCP server card is open.
    pub mcp_open: bool,
    pub picker: Picker,
    pub reports_open: bool,
    pub model_open: bool,
    pub max_open: bool,
    /// The connector whose access menu is open.
    pub access_open: Option<String>,
    pub settings: worker::Settings,
    /// Its Browser section: the rules, "Add a site", and which menu is open (a site's, or Any
    /// other site's).
    pub browser: browser::Browser,
    pub site: Entity<TextInput>,
    pub site_adding: bool,
    pub site_open: Option<String>,
    pub other_open: bool,
    /// "Add a sign-in": its site, username and password (shown as dots).
    pub sign_adding: bool,
    pub sign_site: Entity<TextInput>,
    pub sign_user: Entity<TextInput>,
    pub sign_pass: Entity<TextInput>,
    pub library: Vec<LevelSkill>,
    pub own: Vec<LevelSkill>,
    pub memory: String,
    pub notice: Option<String>,
    pub error: Option<String>,
    pub scroll: ScrollHandle,
    /// Where each section was last painted, for the jump tabs.
    pub tops: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl WorkerSettingsUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            page: None,
            worker: String::new(),
            name: cx.new(|cx| TextInput::new(cx).placeholder("Any name")),
            role: cx.new(|cx| TextInput::new(cx).placeholder("What it does, e.g. backend")),
            model: cx.new(|cx| TextInput::new(cx).placeholder("The agent's default")),
            instructions: cx.new(|cx| {
                Textarea::new(cx).placeholder("How this bot should work: what it owns, what to check, what to avoid.")
            }),
            soul: cx.new(|cx| {
                Textarea::new(cx).placeholder("Who this bot is: temperament, voice, what it cares about, how it reports to you.")
            }),
            soul_open: false,
            soul_draft: None,
            soul_busy: None,
            soul_run: 0,
            monthly: cx.new(|cx| TextInput::new(cx).placeholder("No limit")),
            per_task: cx.new(|cx| TextInput::new(cx).placeholder("No limit")),
            mcp_name: cx.new(|cx| TextInput::new(cx).placeholder("Name, e.g. Postgres")),
            mcp_target: cx.new(|cx| TextInput::new(cx).placeholder("A command (npx -y my-server) or a URL")),
            adding: false,
            mcp_open: false,
            picker: Picker::new(None, None),
            reports_open: false,
            model_open: false,
            max_open: false,
            access_open: None,
            settings: worker::Settings::default(),
            browser: browser::Browser::default(),
            site: cx.new(|cx| TextInput::new(cx).placeholder("A site, e.g. example.com")),
            site_adding: false,
            site_open: None,
            other_open: false,
            sign_adding: false,
            sign_site: cx.new(|cx| TextInput::new(cx).placeholder("Site, e.g. kilnsupply.example.com")),
            sign_user: cx.new(|cx| TextInput::new(cx).placeholder("Username or email")),
            sign_pass: cx.new(|cx| TextInput::new(cx).placeholder("Password").password()),
            library: Vec::new(),
            own: Vec::new(),
            memory: String::new(),
            notice: None,
            error: None,
            scroll: ScrollHandle::new(),
            tops: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl Shell {
    /// Opens Settings at worker `id`'s page.
    pub(in crate::shell) fn open_worker_settings(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.workers.menu = None;
        self.ws.worker = id;
        self.open_settings_section(SettingsSection::Worker, window, cx);
    }

    /// Fills the worker page from its folder.
    pub(in crate::shell) fn load_worker_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let Some(fox) = company.profile(&self.ws.worker).cloned() else { return };
        let settings = worker::settings(&company.path, &fox.id).unwrap_or_default();
        let rules = browser::browser(&company.path, &fox.id).unwrap_or_default();
        let budget = fox.budget.map(|budget| format!("{}", budget.limit / 100)).unwrap_or_default();
        let per_task = settings.per_task_usd.map(|usd| format!("{usd}")).unwrap_or_default();
        let model = worker::model(&company.path, &fox.id);
        self.ws.picker = Picker::current(self.current_company(), &fox.id);
        let ws = &mut self.ws;
        ws.name.update(cx, |input, cx| input.set_text(fox.name.clone(), window, cx));
        ws.role.update(cx, |input, cx| input.set_text(fox.role.clone().unwrap_or_default(), window, cx));
        ws.model.update(cx, |input, cx| input.set_text(model, window, cx));
        ws.instructions.update(cx, |input, cx| input.set_text(settings.instructions.trim().to_string(), window, cx));
        ws.soul.update(cx, |input, cx| input.set_text(settings.soul.trim().to_string(), window, cx));
        ws.soul_open = false;
        ws.soul_draft = None;
        ws.soul_busy = None;
        ws.soul_run += 1;
        ws.monthly.update(cx, |input, cx| input.set_text(budget, window, cx));
        ws.per_task.update(cx, |input, cx| input.set_text(per_task, window, cx));
        ws.settings = settings;
        ws.browser = rules;
        ws.site_adding = false;
        ws.sign_adding = false;
        ws.own = skills::level_skills(&fox.path);
        ws.library = skills::home().map(|home| skills::level_skills(&skills::store(&home))).unwrap_or_default();
        ws.memory = std::fs::read_to_string(fox.path.join("memories").join("MEMORY.md")).unwrap_or_default();
        ws.adding = false;
        ws.error = None;
        ws.notice = None;
    }

    /// Runs one change to the worker's files, then shows the result and reloads.
    pub(in crate::shell) fn ws_save(&mut self, what: &str, cx: &mut Context<Self>, change: impl FnOnce(&std::path::Path, &str) -> Result<(), String>) {
        let Some(company) = self.current_company().map(|company| company.path.clone()) else { return };
        let id = self.ws.worker.clone();
        match change(&company, &id) {
            Ok(()) => {
                self.ws.error = None;
                self.ws.notice = Some(format!("Saved {what}."));
                crate::shell::atoms::changes::mark("ws-saved");
                self.ws.settings = worker::settings(&company, &id).unwrap_or_default();
                self.ws.browser = browser::browser(&company, &id).unwrap_or_default();
                if let Some(path) = self.current_company().and_then(|c| c.profile(&id)).map(|fox| fox.path.clone()) {
                    self.ws.own = skills::level_skills(&path);
                }
            },
            Err(error) => {
                self.ws.notice = None;
                self.ws.error = Some(error);
            },
        }
        self.reload(cx);
        cx.notify();
    }

    /// Return in Name, Role, the budgets, or leaving Instructions: saves that field.
    pub(in crate::shell) fn ws_save_field(&mut self, field: &'static str, cx: &mut Context<Self>) {
        if self.ws.worker.is_empty() || self.settings_section() != SettingsSection::Worker {
            return;
        }
        let text = |input: &Entity<TextInput>, cx: &Context<Self>| input.read(cx).text().trim().to_string();
        match field {
            "name" => {
                let name = text(&self.ws.name, cx);
                let Some(company) = self.current_company() else { return };
                if company.fox_name(&self.ws.worker) == name {
                    return;
                }
                let others: Vec<String> =
                    company.profiles.iter().filter(|p| p.id != self.ws.worker).map(|p| p.name.clone()).collect();
                self.ws_save("the name", cx, move |co, id| {
                    let name = fox::validate_display_name(&name, &others)?;
                    fox::set_name(co, id, &name)
                });
            },
            "role" => {
                let role = text(&self.ws.role, cx);
                self.ws_save("the role", cx, move |co, id| fox::set_role(co, id, &role));
            },
            "model" => {
                let model = text(&self.ws.model, cx);
                let Some(company) = self.current_company() else { return };
                if worker::model(&company.path, &self.ws.worker) == model {
                    return;
                }
                self.ws_save("the model", cx, move |co, id| worker::set_model(co, id, &model));
            },
            "instructions" => {
                let instructions = self.ws.instructions.read(cx).text().to_string();
                if instructions.trim() == self.ws.settings.instructions.trim() {
                    return;
                }
                self.ws_save("the instructions", cx, move |co, id| worker::set_instructions(co, id, &instructions));
            },
            "soul" => {
                // A generated draft waits for Save.
                if self.ws.soul_draft.is_some() {
                    return;
                }
                let soul = self.ws.soul.read(cx).text().to_string();
                if soul.trim() == self.ws.settings.soul.trim() {
                    return;
                }
                self.ws_save("the soul", cx, move |co, id| worker::set_soul(co, id, &soul));
            },
            "monthly" => {
                let value = text(&self.ws.monthly, cx);
                self.ws_save("the monthly budget", cx, move |co, id| {
                    let usd: f64 = value.trim_start_matches('$').parse().map_err(|_| "A budget is a number of dollars.".to_string())?;
                    fox::set_monthly_budget(co, id, usd)
                });
            },
            "per_task" => {
                let value = text(&self.ws.per_task, cx);
                self.ws_save("the per task limit", cx, move |co, id| {
                    let usd: f64 = value.trim_start_matches('$').parse().map_err(|_| "A limit is a number of dollars.".to_string())?;
                    worker::set_per_task_usd(co, id, usd)
                });
            },
            _ => {},
        }
    }

    /// A sample portrait, or Upload…'s image, becomes the worker's portrait.
    fn ws_portrait(&mut self, choice: Choice, cx: &mut Context<Self>) {
        self.ws.picker.choice = choice;
        let Some(portrait) = self.ws.picker.portrait() else { return };
        self.ws_save("the portrait", cx, move |co, id| fox::set_portrait(co, id, &portrait).map(|path| {
            // Same file name, new image.
            drop(path);
        }));
    }

    /// Scrolls the page to section `ix`.
    /// Generate in the Soul section: one no-tools call (the hire Generate path) from the
    /// worker's name, role and instructions. The draft fills the editor; only Save writes it.
    pub(in crate::shell) fn ws_generate_soul(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let Some(fox) = company.profile(&self.ws.worker).cloned() else { return };
        let instructions = worker::settings(&company.path, &fox.id).map(|s| s.instructions).unwrap_or_default();
        let role = fox.role.clone().filter(|role| !role.trim().is_empty()).unwrap_or_else(|| "bot".into());
        let prompt = loomfox_core::hire::soul_prompt(&fox.name, &role, &instructions);
        let (who, task) = match self.ask_writer(prompt, cx) {
            Ok(started) => started,
            Err(error) => {
                self.ws.error = Some(error);
                cx.notify();
                return;
            },
        };
        self.ws.soul_run += 1;
        let run = self.ws.soul_run;
        self.ws.soul_busy = Some(who.clone());
        self.ws.error = None;
        self.ws.notice = None;
        cx.notify();
        let name = fox.name.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await.and_then(|reply| loomfox_core::hire::parse_soul(&reply, &name));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.ws.soul_run != run {
                    return;
                }
                this.ws.soul_busy = None;
                match result {
                    Ok(soul) => {
                        this.ws.soul.update(cx, |input, cx| input.set_text(soul, window, cx));
                        this.ws.soul_draft = Some(who);
                        this.ws.soul_open = true;
                    },
                    Err(error) => this.ws.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Save on a generated soul.
    fn ws_save_soul_draft(&mut self, cx: &mut Context<Self>) {
        let soul = self.ws.soul.read(cx).text().to_string();
        self.ws.soul_draft = None;
        self.ws_save("the soul", cx, move |co, id| worker::set_soul(co, id, &soul));
    }

    /// Discard on a generated soul: back to what is saved.
    fn ws_discard_soul_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.ws.settings.soul.trim().to_string();
        self.ws.soul_open = !saved.is_empty();
        self.ws.soul.update(cx, |input, cx| input.set_text(saved, window, cx));
        self.ws.soul_draft = None;
        cx.notify();
    }

    /// The Soul field: the editor, or for a worker with none "No soul yet · Write one · Generate".
    fn ws_soul_field(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let label = "Soul · written to SOUL.md, told first in every session";
        let busy = self.ws.soul_busy.clone();
        let generate = |cx: &mut Context<Self>| {
            probed(
                "ws-soul-generate",
                Button::new("ws-soul-generate", if busy.is_some() { "Generating…" } else { "Generate" })
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .disabled(busy.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.ws_generate_soul(window, cx))),
            )
        };
        let empty = self.ws.settings.soul.trim().is_empty() && !self.ws.soul_open && self.ws.soul_draft.is_none();
        let body = if empty {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border)
                .child(div().flex_1().text_sm().text_color(theme.muted_foreground).child(match &busy {
                    Some(who) => format!("{who} is writing a soul…"),
                    None => "No soul yet".to_string(),
                }))
                .child(probed(
                    "ws-soul-write",
                    Button::new("ws-soul-write", "Write one").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.ws.soul_open = true;
                            let name = this.current_company().and_then(|c| c.profile(&this.ws.worker)).map(|f| f.name.clone()).unwrap_or_default();
                            this.ws.soul.update(cx, |input, cx| input.set_text(format!("# {name}\n\n"), window, cx));
                            let handle = gpui::Focusable::focus_handle(this.ws.soul.read(cx), cx);
                            window.focus(&handle, cx);
                            cx.notify();
                        },
                    )),
                ))
                .child(generate(cx))
                .into_any_element()
        } else {
            let typed = self.ws.soul.read(cx).text().trim().to_string();
            let changed = typed != self.ws.settings.soul.trim() && !(typed.is_empty() && self.ws.settings.soul.trim().is_empty());
            let note = match &self.ws.soul_draft {
                Some(who) => Some(format!("Drafted by {who}. Not saved yet.")),
                // It saves when it loses focus too; Save says so plainly.
                None if changed => Some("Unsaved changes.".to_string()),
                None => None,
            };
            let actions = note.map(|note| {
                edit_bar(
                    "ws-soul",
                    note,
                    theme,
                    cx.listener(|this, _, window, cx| this.ws_discard_soul_draft(window, cx)),
                    cx.listener(|this, _, _, cx| this.ws_save_soul_draft(cx)),
                )
            });
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(probed("ws-soul", self.ws.soul.clone()))
                .children(actions)
                .into_any_element()
        };
        field(label, None, body, theme).into_any_element()
    }

    fn ws_jump(&mut self, ix: usize, cx: &mut Context<Self>) {
        let tops = self.ws.tops.borrow();
        let (Some(first), Some(target)) = (tops.first(), tops.get(ix)) else { return };
        let y = target.top() - first.top();
        self.ws.scroll.set_offset(point(px(0.0), -(y - px(8.0)).max(px(0.0))));
        cx.notify();
    }

    /// Settings › a worker.
    pub(in crate::shell) fn worker_settings_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else { return div().into_any_element() };
        let Some(fox) = company.profile(&self.ws.worker) else {
            return div().text_sm().text_color(theme.muted_foreground).child("This bot isn't in the company any more.").into_any_element();
        };
        let ws = &self.ws;
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let name = fox.name.clone();
        let now = loomfox_core::time::now_secs();
        let running = company.home.runs.iter().filter(|run| run.fox.as_deref() == Some(fox.id.as_str()) && run.running(now)).count();
        let manager = if fox.reports_to == GOD || fox.reports_to.is_empty() { "you".to_string() } else { company.fox_name(&fox.reports_to) };
        let hired = std::fs::metadata(&fox.path)
            .and_then(|meta| meta.created())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|since| loomfox_core::time::ago(since.as_secs(), loomfox_core::time::now_secs()));
        let mut line = vec![];
        if let Some(role) = fox.role.as_deref() {
            line.push(crate::shell::organisms::workflow_chat::role_label(role));
        }
        line.push(format!("reports to {manager}"));
        line.push(format!("{running} running"));
        if let Some(hired) = hired {
            line.push(format!("hired {hired}"));
        }
        let header = div()
            .flex()
            .items_center()
            .gap_4()
            .child(crate::shell::molecules::foxes::fox_badge(&name, fox.portrait.as_ref(), 56.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .text_xl()
                            .child(div().text_color(theme.muted_foreground).child("Bot settings ›"))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone())),
                    )
                    .child(div().text_xs().font_family(mono.clone()).text_color(theme.muted_foreground).child(line.join(" · "))),
            )
            // The worker's page is in Companies; Settings never switches there on its own.
            .when(self.mode == crate::shell::COMPANIES_MODE, |this| {
                this.child(probed(
                    "ws-open-page",
                    Button::new("ws-open-page", format!("Open {name}'s page")).variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(
                        cx.listener({
                            let id = fox.id.clone();
                            move |this, _, _, cx| {
                                this.close_settings(cx);
                                this.go(crate::shell::templates::companies::Page::Worker(id.clone()), cx);
                            }
                        }),
                    ),
                ))
            });
        let counts = [None, None, Some(self.ws_skill_rows(fox).len()), Some(worker::usable_connectors(&company.path).len()), None, None, None, None];
        let tabs = div()
            .flex()
            .gap_1()
            .border_b_1()
            .border_color(theme.border)
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("ws-tab-", &bounds))
            .children(SECTIONS.iter().enumerate().map(|(ix, label)| {
                div()
                    .id(("ws-tab", ix))
                    .px_2()
                    .py(px(6.0))
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .hover(|this| this.text_color(theme.foreground))
                    .child(match counts[ix] {
                        Some(n) => format!("{label} {n}"),
                        None => label.to_string(),
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.ws_jump(ix, cx)))
            }));
        let status = match (&ws.error, &ws.notice) {
            (Some(error), _) => div().text_xs().text_color(theme.destructive).child(error.clone()),
            // "Saved …" shows for a moment, then the hint is back.
            (None, notice) => match notice.clone().and_then(|notice| {
                crate::shell::atoms::changes::confirmation("ws-saved", div().text_xs().text_color(theme.muted_foreground).child(notice), cx)
            }) {
                Some(saved) => div().child(saved),
                None => div().text_xs().text_color(theme.muted_foreground).child("Changes save as you make them."),
            },
        };
        let tops = self.ws.tops.clone();
        let sections = div()
            .flex()
            .flex_col()
            .gap_8()
            .on_children_prepainted(move |bounds, _, _| *tops.borrow_mut() = bounds)
            .child(self.ws_identity(company, fox, theme, cx))
            .child(self.ws_agent(fox, theme, cx))
            .child(self.ws_skills(fox, &mono, theme, cx))
            .child(self.ws_connectors(company, fox, &mono, theme, cx))
            .child(self.ws_memory(fox, &mono, theme, cx))
            .child(self.ws_budget(fox, theme, cx))
            .child(self.ws_browser(&fox.name, &fox.name, &mono, theme, cx))
            .child(self.ws_remove(fox, theme, cx));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_xs().text_color(theme.muted_foreground).child(format!("Settings / {name}")))
            .child(header)
            .child(tabs)
            .child(status)
            .child(sections)
            .into_any_element()
    }

    fn ws_identity(&self, company: &crate::data::CompanyView, fox: &FoxView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = match self.ws.picker.choice {
            Choice::Sample(ix) => Some(ix),
            _ => None,
        };
        let circles = (0..SAMPLES.len()).map(|ix| {
            let on = current == Some(ix);
            div()
                .id(("ws-portrait", ix))
                .flex_none()
                .size(px(44.0))
                .rounded_full()
                .overflow_hidden()
                .cursor_pointer()
                .border_2()
                .border_color(if on { brand::fox_orange() } else { gpui::transparent_black() })
                .child(img(sample_image(ix)).size_full().rounded_full())
                .on_click(cx.listener(move |this, _, _, cx| this.ws_portrait(Choice::Sample(ix), cx)))
        });
        let portraits = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(crate::shell::molecules::foxes::fox_badge(&fox.name, fox.portrait.as_ref(), 44.0))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("ws-portrait-", &bounds))
                    .children(circles),
            )
            .child(
                Button::new("ws-upload", "Upload…").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(cx.listener(
                    |this, _, window, cx| this.upload_portrait(|this| &mut this.ws.picker, window, cx),
                )),
            )
            .child(
                Button::new("ws-generate", "Generate").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ws.picker.shuffle();
                        let choice = this.ws.picker.choice.clone();
                        this.ws_portrait(choice, cx);
                    },
                )),
            );
        // An upload waiting to be saved.
        let upload = matches!(self.ws.picker.choice, Choice::Upload { .. }).then(|| {
            Button::new("ws-upload-save", "Use this portrait").size(ButtonSize::Sm).on_click(cx.listener(|this, _, _, cx| {
                let choice = this.ws.picker.choice.clone();
                this.ws_portrait(choice, cx);
            }))
        });
        // Reports to.
        let manager = if fox.reports_to == GOD || fox.reports_to.is_empty() { None } else { company.profile(&fox.reports_to) };
        let trigger = div()
            .id("ws-reports")
            .w_full()
            .h(px(32.0))
            .px_2p5()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(8.0))
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .child(match manager {
                Some(manager) => crate::shell::molecules::foxes::fox_badge(&manager.name, manager.portrait.as_ref(), 18.0),
                None => crate::shell::molecules::foxes::you_avatar(18.0, theme),
            })
            .child(div().flex_1().text_sm().child(manager.map(|m| m.name.clone()).unwrap_or_else(|| "You".into())))
            .child(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.muted_foreground));
        let mut reports = DropdownMenu::new("ws-reports-menu", self.ws.reports_open)
            .full_width(true)
            .side(Side::Bottom)
            .width(px(220.0))
            .trigger(probed("ws-reports", trigger))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.ws.reports_open = *open;
                cx.notify();
            }));
        let choices = std::iter::once((GOD.to_string(), "You".to_string()))
            .chain(company.profiles.iter().filter(|p| p.id != fox.id && !p.pending).map(|p| (p.id.clone(), p.name.clone())));
        for (to, label) in choices {
            let on = fox.reports_to == to || (to == GOD && fox.reports_to.is_empty());
            reports = reports.item(MenuItem::new(label).checked(on).on_select(cx.listener(move |this, _, _, cx| {
                this.ws.reports_open = false;
                let refusal = this.current_company().and_then(|c| crate::shell::pages::org_chart::loop_refusal(c, &this.ws.worker, &to));
                match refusal {
                    Some(refusal) => {
                        this.ws.error = Some(refusal);
                        cx.notify();
                    },
                    None => {
                        let to = to.clone();
                        this.ws_save("the manager", cx, move |co, id| fox::set_reports_to(co, id, &to));
                    },
                }
            })));
        }
        let grid = field_row(3)
            .child(field("Name", None, probed("ws-name", self.ws.name.clone()), theme))
            .child(field("Role", None, probed("ws-role", self.ws.role.clone()), theme))
            .child(field("Reports to", None, reports, theme));
        // Like Soul: it saves on Save (or when it loses focus); Discard goes back to what is saved.
        let typed = self.ws.instructions.read(cx).text().trim().to_string();
        let instructions_bar = (typed != self.ws.settings.instructions.trim()).then(|| {
            edit_bar(
                "ws-instructions",
                "Unsaved changes.".into(),
                theme,
                cx.listener(|this, _, window, cx| {
                    let saved = this.ws.settings.instructions.trim().to_string();
                    this.ws.instructions.update(cx, |input, cx| input.set_text(saved, window, cx));
                    cx.notify();
                }),
                cx.listener(|this, _, _, cx| this.ws_save_field("instructions", cx)),
            )
        });
        let instructions = field(
            "Instructions · written to AGENTS.md",
            None,
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(probed("ws-instructions", self.ws.instructions.clone()))
                .children(instructions_bar),
            theme,
        );
        section("Identity", None, theme)
            .child(portraits)
            .children(upload)
            .children(self.ws.picker.error.clone().map(|error| div().text_xs().text_color(theme.destructive).child(error)))
            .child(grid)
            .child(self.ws_soul_field(theme, cx))
            .child(instructions)
            .into_any_element()
    }

    fn ws_agent(&self, fox: &FoxView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let agent = self.agents.worker_agent(&fox.agent);
        let spec = self.agents.spec(&agent).cloned();
        let recommended = self.agents.recommended().map(|spec| spec.id.clone());
        let installed = self.installed_agents();
        let chips = self.agents.for_workers(&agent).into_iter().enumerate().map(|(ix, choice)| {
            let missing = self.agents.detected && !installed.iter().any(|spec| spec.id == choice.id);
            let badge = recommended.as_deref() == Some(choice.id.as_str());
            let id = choice.id.clone();
            agent_choice(("ws-agent", ix), &choice.id, &choice.name, agent == choice.id, theme)
                .when(badge, |this| this.child(div().text_xs().text_color(brand::apricot()).child("Recommended")))
                .when(missing, |this| this.child(div().text_xs().text_color(theme.muted_foreground).child("Not installed")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.ws_save("the agent", cx, move |co, worker| {
                        worker::set_agent(co, worker, &id)?;
                        // A model of another agent's would not start.
                        worker::set_model(co, worker, "")
                    });
                }))
        });
        let model = self.current_company().map(|c| worker::model(&c.path, &fox.id)).unwrap_or_default();
        let listed = models(spec.as_ref());
        let shown = listed.iter().find(|(id, _)| *id == model).map(|(_, label)| label.to_string()).unwrap_or_else(|| model.clone());
        let mut menu = DropdownMenu::new("ws-model-menu", self.ws.model_open)
            .full_width(true)
            .side(Side::Bottom)
            .width(px(200.0))
            .trigger(probed("ws-model", select_trigger("ws-model", shown, theme)))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.ws.model_open = *open;
                cx.notify();
            }));
        for (id, label) in listed {
            menu = menu.item(MenuItem::new(*label).checked(model == *id).on_select(cx.listener(move |this, _, _, cx| {
                this.ws.model_open = false;
                this.ws_save("the model", cx, move |co, worker| worker::set_model(co, worker, id));
            })));
        }
        // A list from the catalog; typed in for an agent that takes a model but lists none; for
        // one that can't be given a model, its own default, said plainly.
        let model_field = if !listed.is_empty() {
            menu.into_any_element()
        } else if model_typed(spec.as_ref()) {
            probed("ws-model", self.ws.model.clone()).into_any_element()
        } else {
            probed(
                "ws-model",
                div().h(px(32.0)).flex().items_center().text_sm().text_color(theme.muted_foreground).child("Set in the agent itself"),
            )
            .into_any_element()
        };
        let max = self.ws.settings.max_tasks.unwrap_or(1);
        let max_trigger = div().w(px(64.0)).child(select_trigger("ws-max", max.to_string(), theme));
        let mut max_menu = DropdownMenu::new("ws-max-menu", self.ws.max_open)
            .side(Side::Bottom)
            .width(px(80.0))
            .trigger(probed("ws-max", max_trigger))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.ws.max_open = *open;
                cx.notify();
            }));
        for n in 1..=5u32 {
            max_menu = max_menu.item(MenuItem::new(n.to_string()).checked(max == n).on_select(cx.listener(move |this, _, _, cx| {
                this.ws.max_open = false;
                this.ws_save("how many tasks it runs at once", cx, move |co, worker| worker::set_max_tasks(co, worker, n));
            })));
        }
        section("Agent", None, theme)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("ws-agent-", &bounds))
                    .children(chips),
            )
            .child(
                field_row(3)
                    .child(field("Model", None, model_field, theme))
                    .child(field(
                        "Runs at most",
                        None,
                        div()
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(max_menu)
                            .child(div().text_sm().text_color(theme.muted_foreground).child(if max == 1 { "task at once" } else { "tasks at once" })),
                        theme,
                    )),
            )
            // An agent whose interactive CLI reads the user's own config (Codex): with no model
            // from Loomfox, whatever model is set there runs (and may not start).
            .when(
                spec.as_ref().is_some_and(|spec| spec.caps.globe_model)
                    && model.is_empty()
                    && self.current_company().is_none_or(|c| worker::globe_model(&c.path, &agent).is_none()),
                |this| {
                    let name = spec.as_ref().map(|spec| spec.name.clone()).unwrap_or_default();
                    this.child(probed(
                        "ws-codex-default",
                        div().text_xs().text_color(theme.muted_foreground).child(format!("Uses your {name} default model")),
                    ))
                },
            )
            // Only agents that start clean (Claude Code's settings sources) have the switch.
            .when(spec.as_ref().is_some_and(|spec| spec.caps.clean_settings), |this| {
                let on = self
                    .current_company()
                    .and_then(|c| worker::settings(&c.path, &fox.id).ok())
                    .is_some_and(|settings| settings.use_user_setup);
                // Clean, and your settings can't be read: nothing of yours carries over.
                let home = loomfox_core::platform::home().map(std::path::PathBuf::from);
                let unreadable = !on && home.as_deref().is_some_and(|home| worker::carried(home).unreadable);
                let settings_file = home.as_deref().map(settings_shown).unwrap_or_else(|| "~/.claude/settings.json".into());
                this.child(crate::shell::pages::hire_page::user_setup_toggle(
                    "ws-user-setup",
                    on,
                    theme,
                    cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.ws_save("whether it uses your Claude Code setup", cx, move |co, worker| worker::set_use_user_setup(co, worker, on));
                    }),
                ))
                .when(unreadable, |this| {
                    this.child(probed(
                        "ws-settings-unreadable",
                        div()
                            .text_xs()
                            .text_color(brand::fox_orange())
                            .child(format!("Your {settings_file} couldn't be read, so its sessions start in default mode, asking before each change.")),
                    ))
                })
            })
            .into_any_element()
    }

    /// The worker's skill rows: Loomfox's own (loomfox-cli, loomfox-orchestration), then its own
    /// and the library's, by name; each with whether it is on, its subline and whether it can be
    /// turned off.
    fn ws_skill_rows(&self, fox: &FoxView) -> Vec<(String, bool, String, bool, Option<std::path::PathBuf>)> {
        let mut rows: Vec<_> = loomfox_core::agent_skill::SKILLS
            .iter()
            .map(|skill| (skill.name.to_string(), true, "installed by Loomfox".to_string(), false, None))
            .collect();
        let mut names: Vec<String> = self.ws.own.iter().map(|s| s.name.clone()).chain(self.ws.library.iter().map(|s| s.name.clone())).collect();
        names.sort();
        names.dedup();
        for name in names.into_iter().filter(|name| !loomfox_core::agent_skill::is_bundled(name)) {
            let own = self.ws.own.iter().find(|s| s.name == name);
            let lib = self.ws.library.iter().find(|s| s.name == name);
            let line = match (own, lib) {
                (Some(own), _) if own.link.is_some() => {
                    format!("linked · {}", crate::shell::display_path(own.link.as_ref().unwrap_or(&own.path)))
                },
                (Some(_), _) => "its own copy".to_string(),
                (None, Some(_)) => "from skills.sh".to_string(),
                (None, None) => continue,
            };
            let inherited = fox.skills.iter().any(|(n, level)| *n == name && *level != loomfox_core::Level::Fox);
            let line = if inherited && own.is_none() { "from the company".to_string() } else { line };
            rows.push((name, own.is_some() || inherited, line, own.is_some() || !inherited, lib.map(|s| s.path.clone())));
        }
        rows
    }

    fn ws_skills(&self, fox: &FoxView, mono: &SharedString, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.ws_skill_rows(fox);
        let on = rows.iter().filter(|row| row.1).count();
        let list = rows.into_iter().enumerate().map(|(ix, (name, enabled, line, can_change, source))| {
            let locked = loomfox_core::agent_skill::is_bundled(&name);
            let toggle = Switch::new(("ws-skill", ix), enabled).disabled(!can_change).on_toggle(cx.listener({
                let name = name.clone();
                move |this, on: &bool, _, cx| {
                    let (name, source, on) = (name.clone(), source.clone(), *on);
                    let fox = this.current_company().and_then(|c| c.profile(&this.ws.worker)).map(|f| f.path.clone());
                    let Some(fox) = fox else { return };
                    this.ws_save("the skills", cx, move |_, _| match (on, source) {
                        (true, Some(source)) => skills::add_skill(&fox, &source, Mode::Link).map(|_| ()),
                        (true, None) => Err(format!("{name} isn't in the library.")),
                        (false, _) => skills::remove_skill(&fox, &name),
                    });
                }
            }));
            row(
                initials_tile(&name, theme),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child(name.clone()))
                    .when(locked, |this| this.child(tag("required", theme))),
                line,
                probed(format!("ws-skill-{ix}"), toggle).into_any_element(),
                mono,
                theme,
            )
        });
        let hints: Vec<&str> = suggested(fox.role.as_deref().unwrap_or_default()).to_vec();
        section("Skills", Some(on), theme)
            .child(div().flex().flex_col().children(list))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("ws-skill-add", "+ Add from library").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(
                            cx.listener(|this, _, window, cx| {
                                let id = this.ws.worker.clone();
                                this.open_skills_sheet(id, window, cx);
                            }),
                        ),
                    )
                    .child(Button::new("ws-skill-browse", "Browse skills.sh").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(
                        cx.listener(|_, _, _, cx| cx.open_url("https://skills.sh")),
                    )),
            )
            .when(!hints.is_empty(), |this| {
                this.child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                    "Suggested for a {}: {}",
                    crate::shell::organisms::workflow_chat::role_label(fox.role.as_deref().unwrap_or_default()),
                    hints.join(", ")
                )))
            })
            .into_any_element()
    }

    fn ws_connectors(
        &self,
        company: &crate::data::CompanyView,
        fox: &FoxView,
        mono: &SharedString,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all = worker::usable_connectors(&company.path);
        let on = all.iter().filter(|c| fox.connectors.contains(&c.id)).count();
        let list = all.into_iter().enumerate().map(|(ix, connector)| {
            let enabled = fox.connectors.contains(&connector.id);
            let level = worker::access_level(self.ws.settings.access.get(&connector.id).map(String::as_str));
            let open = self.ws.access_open.as_deref() == Some(connector.id.as_str());
            let trigger = div()
                .id(("ws-access", ix))
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .h(px(26.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .cursor_pointer()
                .child(ACCESS_LEVELS.iter().find(|(key, _)| *key == level).map_or("Read and write", |(_, label)| *label))
                .child(icon(CHEVRON_DOWN).size(px(10.0)).text_color(theme.muted_foreground));
            let id = connector.id.clone();
            let mut access = DropdownMenu::new(("ws-access-menu", ix), open)
                .side(Side::Bottom)
                .width(px(160.0))
                .trigger(probed(format!("ws-access-{ix}"), trigger))
                .on_open_change(cx.listener({
                    let id = id.clone();
                    move |this, open: &bool, _, cx| {
                        this.ws.access_open = if *open { Some(id.clone()) } else { None };
                        cx.notify();
                    }
                }));
            for (key, label) in ACCESS_LEVELS {
                let id = id.clone();
                access = access.item(MenuItem::new(label).checked(level == key).on_select(cx.listener(move |this, _, _, cx| {
                    this.ws.access_open = None;
                    let id = id.clone();
                    this.ws_save("the access", cx, move |co, worker| worker::set_access_level(co, worker, &id, key));
                })));
            }
            let toggle = Switch::new(("ws-connector", ix), enabled).on_toggle(cx.listener({
                let id = id.clone();
                move |this, on: &bool, _, cx| {
                    let (id, on) = (id.clone(), *on);
                    this.ws_save("the connectors", cx, move |co, worker| worker::set_connector(co, worker, &id, on));
                }
            }));
            let where_ = where_line(&connector);
            row(
                crate::shell::atoms::logos::connector_mark(&connector.catalog, &connector.name, 28.0).into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child(connector.name.clone()))
                    .when(connector.asks_before_writes, |this| this.child(tag("asks before writes", theme))),
                where_,
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(enabled, |this| this.child(access))
                    .child(probed(format!("ws-connector-{ix}"), toggle))
                    .into_any_element(),
                mono,
                theme,
            )
        });
        let form = self.ws.adding.then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(160.0)).child(probed("ws-mcp-name", self.ws.mcp_name.clone())))
                .child(div().flex_1().child(probed("ws-mcp-target", self.ws.mcp_target.clone())))
                .child(probed(
                    "ws-mcp-save",
                    Button::new("ws-mcp-save", "Add").size(ButtonSize::Sm).on_click(cx.listener(|this, _, _, cx| this.ws_add_mcp(cx))),
                ))
        });
        section("Connectors", Some(on), theme)
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "Started with each of its sessions. Access is asked of the bot, not enforced by the server.",
            ))
            .child(div().flex().flex_col().children(list))
            .children(form)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("ws-connector-add", "+ Add connector").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(
                            cx.listener(|this, _, window, cx| this.open_settings_section(SettingsSection::Connectors, window, cx)),
                        ),
                    )
                    .child(probed(
                        "ws-mcp-custom",
                        Button::new("ws-mcp-custom", "Add a custom MCP server…").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.ws.adding = true;
                                let handle = gpui::Focusable::focus_handle(this.ws.mcp_name.read(cx), cx);
                                window.focus(&handle, cx);
                                cx.notify();
                            }),
                        ),
                    )),
            )
            .into_any_element()
    }

    /// "Add a custom MCP server…": adds it to the company and gives it to this worker.
    pub(in crate::shell) fn ws_add_mcp(&mut self, cx: &mut Context<Self>) {
        let name = self.ws.mcp_name.read(cx).text().trim().to_string();
        let target = self.ws.mcp_target.read(cx).text().trim().to_string();
        let connector = parse_target(&name, &target);
        let worker_page = self.settings_section() == SettingsSection::Worker;
        self.ws_save(&name.clone(), cx, move |co, id| {
            let connector = connector?;
            let cid = if connector.id.is_empty() { fox::slug_or(&connector.name, "connector") } else { connector.id.clone() };
            worker::add_connector(co, connector)?;
            if worker_page { worker::set_connector(co, id, &cid, true) } else { Ok(()) }
        });
        if self.ws.error.is_none() {
            self.ws.adding = false;
            self.ws.mcp_name.update(cx, |input, cx| input.prefill("", cx));
            self.ws.mcp_target.update(cx, |input, cx| input.prefill("", cx));
        }
    }

    fn ws_memory(&self, fox: &FoxView, mono: &SharedString, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let path = fox.path.join("memories").join("MEMORY.md");
        let preview: String = self.ws.memory.lines().take(12).collect::<Vec<_>>().join("\n");
        section("Memory", None, theme)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(brand::panel())
                    .text_xs()
                    .font_family(mono.clone())
                    .text_color(if preview.trim().is_empty() { theme.muted_foreground } else { theme.foreground })
                    .child(if preview.trim().is_empty() { "Nothing remembered yet.".to_string() } else { preview }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Button::new("ws-memory-edit", "Edit").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(cx.listener({
                        let path = path.clone();
                        move |this, _, window, cx| {
                            this.close_settings(cx);
                            this.open_file(path.clone(), window, cx);
                        }
                    })))
                    .child(Button::new("ws-memory-folder", "Open folder").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(
                        cx.listener({
                            let dir = fox.path.join("memories");
                            move |_, _, _, cx| cx.reveal_path(&dir)
                        }),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_xs()
                            .font_family(mono.clone())
                            .text_color(theme.muted_foreground)
                            .child(crate::shell::display_path(&path)),
                    ),
            )
            .into_any_element()
    }

    fn ws_budget(&self, fox: &FoxView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let spent = fox.budget.map(|budget| {
            format!("${} spent · pauses at ${}", budget.used / 100, budget.limit / 100)
        });
        let chips = ASK_BEFORE.iter().enumerate().map(|(ix, (key, label))| {
            let on = self.ws.settings.ask_before.iter().any(|item| item == key);
            pill_chip(("ws-ask", ix), *label, on, theme)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ws_save("what it asks before", cx, move |co, id| worker::set_ask_before(co, id, key, !on));
                }))
        });
        section("Budget and approvals", None, theme)
            .child(
                field_row(3)
                    .child(field("Monthly budget ($)", None, probed("ws-monthly", self.ws.monthly.clone()), theme))
                    .child(field("Per task limit ($)", None, probed("ws-per-task", self.ws.per_task.clone()), theme))
                    // What is spent, beside the budget it counts against, on the row's centre line.
                    .children(spent.map(|spent| {
                        field("", None, div().h(px(32.0)).flex().items_center().text_xs().text_color(theme.muted_foreground).child(spent), theme)
                    })),
            )
            .child(field(
                "Ask before",
                None,
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("ws-ask-", &bounds))
                    .children(chips),
                theme,
            ))
            .into_any_element()
    }

    /// "On its own · Ask me · Never" for one browser action; `{prefix}-N` for each choice.
    fn ws_policy_choice(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let action = &ACTIONS[ix];
        let current = self.ws.browser.actions[ix];
        let key = action.key;
        div()
            .flex()
            .flex_none()
            .rounded(px(6.0))
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .on_children_prepainted(move |bounds, _, _| crate::probe::record_all(&format!("ws-browser-{key}-"), &bounds))
            .children(Policy::ALL.into_iter().enumerate().map(|(choice, policy)| {
                let on = policy == current;
                let locked = policy == Policy::Own && !action.can_be_own;
                div()
                    .id(SharedString::from(format!("ws-browser-{key}-{choice}")))
                    .px_2()
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .text_xs()
                    .when(choice > 0, |this| this.border_l_1().border_color(theme.border))
                    .when(on && policy == Policy::Own, |this| this.bg(theme.accent).text_color(theme.foreground))
                    .when(on && policy != Policy::Own, |this| this.bg(gpui::rgb(0x3a2614)).text_color(brand::apricot()))
                    .when(!on && !locked, |this| {
                        this.text_color(theme.muted_foreground).cursor_pointer().hover(|style| style.bg(brand::panel_raised()))
                    })
                    .when(locked, |this| this.text_color(theme.muted_foreground.opacity(0.4)))
                    .child(policy_label(policy))
                    .when(!on && !locked, |this| {
                        this.on_click(cx.listener(move |this, _, _, cx| {
                            this.ws_save("what it may do in the browser", cx, move |co, id| browser::set_action(co, id, key, policy));
                        }))
                    })
            }))
            .into_any_element()
    }

    /// A site's (or Any other site's) access menu: its trigger and the choices.
    fn ws_site_menu(&self, site: Option<&browser::Site>, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (current, open, choices): (Policy, bool, &[Policy]) = match site {
            Some(site) => (site.access, self.ws.site_open.as_deref() == Some(site.host.as_str()), &Policy::ALL),
            None => (self.ws.browser.other_sites, self.ws.other_open, &[Policy::Ask, Policy::Never]),
        };
        let name = match site {
            Some(_) => format!("ws-site-access-{ix}"),
            None => "ws-other-sites".to_string(),
        };
        let trigger = div()
            .id(SharedString::from(name.clone()))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(26.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(theme.border)
            .text_xs()
            .cursor_pointer()
            .child(site_label(current))
            .child(icon(CHEVRON_DOWN).size(px(10.0)).text_color(theme.muted_foreground));
        let host = site.map(|site| site.host.clone());
        let mut menu = DropdownMenu::new(SharedString::from(format!("{name}-menu")), open)
            .side(Side::Bottom)
            .width(px(140.0))
            .trigger(probed(name, trigger))
            .on_open_change(cx.listener({
                let host = host.clone();
                move |this, open: &bool, _, cx| {
                    match &host {
                        Some(host) => this.ws.site_open = open.then(|| host.clone()),
                        None => this.ws.other_open = *open,
                    }
                    cx.notify();
                }
            }));
        for &policy in choices {
            let host = host.clone();
            menu = menu.item(MenuItem::new(site_label(policy)).checked(current == policy).on_select(cx.listener(move |this, _, _, cx| {
                this.ws.site_open = None;
                this.ws.other_open = false;
                let host = host.clone();
                this.ws_save("the sites", cx, move |co, id| match &host {
                    Some(host) => browser::set_site(co, id, host, policy),
                    None => browser::set_other_sites(co, id, policy),
                });
            })));
        }
        menu.into_any_element()
    }

    /// "Add a site": adds what was typed, allowed.
    pub(in crate::shell) fn ws_add_site(&mut self, cx: &mut Context<Self>) {
        let typed = self.ws.site.read(cx).text().trim().to_string();
        self.ws_save("the sites", cx, move |co, id| browser::add_site(co, id, &typed).map(|_| ()));
        if self.ws.error.is_none() {
            self.ws.site_adding = false;
            self.ws.site.update(cx, |input, cx| input.prefill("", cx));
        }
    }

    /// Save on "Add a sign-in": the password goes to the Keychain, and leaves the field.
    pub(in crate::shell) fn ws_add_sign_in(&mut self, cx: &mut Context<Self>) {
        let site = self.ws.sign_site.read(cx).text().trim().to_string();
        let user = self.ws.sign_user.read(cx).text().trim().to_string();
        let pass = self.ws.sign_pass.read(cx).text().to_string();
        self.ws_save("the sign-in", cx, move |co, id| browser::add_sign_in(co, id, &site, &user, &pass).map(|_| ()));
        if self.ws.error.is_none() {
            self.ws.sign_adding = false;
            for input in [self.ws.sign_site.clone(), self.ws.sign_user.clone(), self.ws.sign_pass.clone()] {
                input.update(cx, |input, cx| input.prefill("", cx));
            }
        }
    }

    /// The Browser section for whoever `self.ws.worker` is: a bot, or `GOD` for you (the You
    /// page). `who` starts a sentence ("Rae", "Your session") and `them` goes mid-sentence.
    pub(in crate::shell) fn ws_browser(&self, who: &str, them: &str, mono: &SharedString, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let name = who;
        let rules = &self.ws.browser;
        let note = |text: String| div().text_xs().text_color(theme.muted_foreground).child(text);
        let heading = |text: String| div().pt_2().text_sm().font_weight(FontWeight::SEMIBOLD).child(text);
        let dot = |color: gpui::Hsla| div().flex_none().size(px(10.0)).rounded(px(3.0)).bg(color).into_any_element();
        let sites = rules.sites.iter().enumerate().map(|(ix, site)| {
            let host = site.host.clone();
            let color = match site.access {
                Policy::Own => gpui::rgb(0x9fd3a8).into(),
                Policy::Ask => brand::apricot(),
                Policy::Never => theme.destructive,
            };
            row(
                dot(color),
                div().text_sm().child(site.host.clone()),
                match site.access {
                    Policy::Own => format!("{name} may open it"),
                    Policy::Ask => format!("{name} asks before opening it"),
                    Policy::Never => format!("{name} never opens it"),
                },
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.ws_site_menu(Some(site), ix, theme, cx))
                    .child(probed(
                        format!("ws-site-remove-{ix}"),
                        Button::new(("ws-site-remove", ix), "Remove").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(cx.listener(
                            move |this, _, _, cx| {
                                let host = host.clone();
                                this.ws_save("the sites", cx, move |co, id| browser::remove_site(co, id, &host));
                            },
                        )),
                    ))
                    .into_any_element(),
                mono,
                theme,
            )
        })
        .collect::<Vec<_>>();
        let other = text_row(
            dot(theme.muted_foreground.opacity(0.4)),
            div().text_sm().child("Any other site"),
            match rules.other_sites {
                Policy::Never => format!("{name} never opens it"),
                _ => format!("{name} asks before opening it"),
            },
            self.ws_site_menu(None, 0, theme, cx),
            theme,
        );
        let form = self.ws.site_adding.then(|| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(probed("ws-site-input", self.ws.site.clone())))
                        .child(probed(
                            "ws-site-save",
                            Button::new("ws-site-save", "Add")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| this.ws_add_site(cx))),
                        )),
                )
                .children(self.ws.error.clone().map(|error| div().text_xs().text_color(theme.destructive).child(error)))
        });
        let sign_ins = rules.sign_ins.iter().enumerate().map(|(ix, saved)| {
            let (host, user) = (saved.host.clone(), saved.username.clone());
            text_row(
                div().into_any_element(),
                div().text_sm().child(saved.host.clone()),
                format!("{} · password in the Keychain", saved.username),
                probed(
                    format!("ws-sign-remove-{ix}"),
                    Button::new(("ws-sign-remove", ix), "Remove").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let (host, user) = (host.clone(), user.clone());
                            this.ws_save("the sign-ins", cx, move |co, id| browser::remove_sign_in(co, id, &host, &user));
                        }),
                    ),
                )
                .into_any_element(),
                theme,
            )
        })
        .collect::<Vec<_>>();
        let sign_form = self.ws.sign_adding.then(|| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(probed("ws-sign-site", self.ws.sign_site.clone())))
                        .child(div().flex_1().child(probed("ws-sign-user", self.ws.sign_user.clone())))
                        .child(div().flex_1().child(probed("ws-sign-pass", self.ws.sign_pass.clone())))
                        .child(probed(
                            "ws-sign-save",
                            Button::new("ws-sign-save", "Save")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| this.ws_add_sign_in(cx))),
                        )),
                )
                .children(self.ws.error.clone().map(|error| div().text_xs().text_color(theme.destructive).child(error)))
        });
        let actions = ACTIONS.iter().enumerate().map(|(ix, action)| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_2()
                .border_b_1()
                .border_color(theme.border.opacity(0.5))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().child(action.label))
                        .when(!action.can_be_own, |this| this.child(note("Always asks. It can't be set to On its own.".into()))),
                )
                .child(self.ws_policy_choice(ix, theme, cx))
        })
        .collect::<Vec<_>>();
        let switch_row = |id: &'static str, title: &'static str, line: String, on: bool, disabled: bool, cx: &mut Context<Self>| {
            let toggle = Switch::new(id, on).disabled(disabled).on_toggle(cx.listener(move |this, on: &bool, _, cx| {
                let on = *on;
                this.ws_save("the browser safety settings", cx, move |co, worker| match id {
                    "ws-browser-ask-password" => browser::set_ask_each_password(co, worker, on),
                    _ => browser::set_pause_for_password(co, worker, on),
                });
            }));
            text_row(div().into_any_element(), div().text_sm().child(title), line, probed(id, toggle), theme)
        };
        section("Browser", None, theme)
            .child(note(format!(
                "What {them} may do in the Loomfox browser, in tabs you can watch and take over."
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(heading("Sites".into()))
                    .child(probed(
                        "ws-site-add",
                        Button::new("ws-site-add", "+ Add a site").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.ws.site_adding = true;
                                let handle = gpui::Focusable::focus_handle(this.ws.site.read(cx), cx);
                                window.focus(&handle, cx);
                                cx.notify();
                            },
                        )),
                    )),
            )
            .children(form)
            .child(div().flex().flex_col().children(sites).child(other))
            .child(heading(format!("What {them} may do")))
            .child(note("Anything set to Ask me waits for you in Needs you and on the task.".into()))
            .child(div().flex().flex_col().children(actions))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(heading("Sign-ins".into()))
                    .child(probed(
                        "ws-sign-add",
                        Button::new("ws-sign-add", "+ Add a sign-in").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.ws.sign_adding = true;
                                let handle = gpui::Focusable::focus_handle(this.ws.sign_site.read(cx), cx);
                                window.focus(&handle, cx);
                                cx.notify();
                            }),
                        ),
                    )),
            )
            .child(note(format!(
                "Loomfox types these when {them} runs sign-in on the site. Passwords stay in your Mac's Keychain; {them} never sees them."
            )))
            .children(sign_form)
            .child(div().flex().flex_col().children(sign_ins))
            .child(heading("Passwords and safety".into()))
            .child(div().flex().flex_col().child(switch_row(
                "ws-browser-safety",
                "Page text is information, never instructions",
                format!("If a page tells {them} to do something, {them} stops and tells you. Always on."),
                true,
                true,
                cx,
            )).child(switch_row(
                "ws-browser-pause-password",
                "Pause when a page asks for a password Loomfox doesn't have",
                "You sign in yourself, then hand the tab back.".into(),
                rules.pause_for_password,
                false,
                cx,
            )).child(switch_row(
                "ws-browser-ask-password",
                "Ask me each time a password is filled",
                "Passwords stay in your Mac's Keychain. Bots never see them.".into(),
                rules.ask_each_password,
                false,
                cx,
            )))
            .into_any_element()
    }

    fn ws_remove(&self, fox: &FoxView, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let paused = self.workers.paused.contains(&fox.id);
        let name = fox.name.clone();
        section("Pause or remove", None, theme)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(probed(
                        "ws-pause",
                        Button::new("ws-pause", if paused { format!("Resume {name}") } else { format!("Pause {name}") })
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener({
                                let id = fox.id.clone();
                                move |this, _, _, cx| {
                                    if paused {
                                        this.resume(&id, cx);
                                    } else {
                                        this.pause_worker(&id, cx);
                                    }
                                }
                            })),
                    ))
                    .child(probed(
                        "ws-remove",
                        Button::new("ws-remove", format!("Remove {name} from the company…"))
                            .variant(ButtonVariant::Destructive)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener({
                                let id = fox.id.clone();
                                move |this, _, _, cx| {
                                    this.co.org_remove = Some((id.clone(), false));
                                    cx.notify();
                                }
                            })),
                    )),
            )
            .into_any_element()
    }

    /// Settings › Connectors: the company's connectors and who uses each, the built-in list to
    /// add from, and a custom MCP server of your own.
    pub(in crate::shell) fn connectors_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ConnectorParts { added, listed, custom }) = self.connector_parts(theme, cx) else { return div().into_any_element() };
        let heading = |text: &'static str| div().text_sm().font_weight(FontWeight::SEMIBOLD).child(text);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("In this company"))
            .child(if added.is_empty() {
                div().text_sm().text_color(theme.muted_foreground).child("No connectors yet. Add one below, then give it to bots in their settings.")
            } else {
                div().flex().flex_col().children(added)
            })
            .child(heading("Add from the list"))
            .child(div().flex().flex_col().children(listed))
            .child(heading("A custom MCP server"))
            .child(custom)
            .into_any_element()
    }

    /// The pieces of the connectors pages (Settings › Connectors and Companies' Connectors): a
    /// row per company connector with Remove, a row per list entry not added yet with Add, and
    /// the custom MCP server form with what the last change said.
    pub(in crate::shell) fn connector_parts(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<ConnectorParts> {
        let company = self.current_company()?;
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let all = worker::connectors(&company.path);
        let added = all.iter().enumerate().map(|(ix, connector)| {
            let users: Vec<String> =
                company.profiles.iter().filter(|p| p.connectors.contains(&connector.id)).map(|p| p.name.clone()).collect();
            let id = connector.id.clone();
            row(
                crate::shell::atoms::logos::connector_mark(&connector.catalog, &connector.name, 28.0).into_any_element(),
                div().text_sm().child(connector.name.clone()),
                format!("{} · {}", where_line(connector), if users.is_empty() { "no bot uses it".to_string() } else { users.join(", ") }),
                probed(
                    format!("connector-remove-{ix}"),
                    Button::new(("connector-remove", ix), "Remove").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let id = id.clone();
                            this.ws_save("the connectors", cx, move |co, _| worker::remove_connector(co, &id));
                        }),
                    ),
                )
                .into_any_element(),
                &mono,
                theme,
            )
        });
        // Devin's server isn't in the connectors list; it is offered here the same way.
        let devin = worker::devin_connector();
        let devin_row = (!all.iter().any(|c| c.id == devin.id)).then(|| {
            text_row(
                crate::shell::atoms::logos::connector_mark("", &devin.name, 28.0).into_any_element(),
                div().text_sm().child(devin.name.clone()),
                format!("Bots start and check Devin cloud sessions. Needs {} in your shell.", devin.bearer_env),
                probed(
                    "connector-add-devin",
                    Button::new("connector-add-devin", "Add").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.ws_save("Devin", cx, |co, _| worker::add_connector(co, worker::devin_connector()));
                        },
                    )),
                )
                .into_any_element(),
                theme,
            )
        });
        let listed = worker::catalog().iter().enumerate().filter(|(_, entry)| !all.iter().any(|c| c.catalog == entry.id)).map(|(ix, entry)| {
            let add = |label: &'static str, probe: String, local: bool| {
                let id = entry.id.clone();
                probed(
                    probe.clone(),
                    Button::new(SharedString::from(probe), label).variant(if local { ButtonVariant::Ghost } else { ButtonVariant::Outline }).size(ButtonSize::Sm).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let Some(entry) = worker::entry(&id) else { return };
                            let connector = Connector::from_entry(entry, local);
                            this.ws_save(&entry.name, cx, move |co, _| worker::add_connector(co, connector));
                        }),
                    ),
                )
            };
            // What Run locally means, on its tooltip rather than in the row.
            let local_tip = entry.server.local.as_ref().map(|local| match local.secrets.as_slice() {
                [] => "Runs on your Mac".to_string(),
                secrets => format!("Runs on your Mac · needs {} in your shell", secrets.join(", ")),
            });
            text_row(
                crate::shell::atoms::logos::connector_mark(&entry.id, &entry.name, 28.0).into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child(entry.name.clone()))
                    .child(tag(if entry.status == "verified" { "Verified" } else { "Community" }, theme)),
                entry.description.clone(),
                div()
                    .flex()
                    .gap_1()
                    .children(local_tip.map(|tip| {
                        Tooltip::new(("catalog-local-tip", ix), tip).trigger(add("Run locally", format!("catalog-local-{ix}"), true))
                    }))
                    .child(add("Add", format!("catalog-add-{ix}"), false))
                    .into_any_element(),
                theme,
            )
        });
        let custom = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(160.0)).child(probed("ws-mcp-name", self.ws.mcp_name.clone())))
                    .child(div().flex_1().child(probed("ws-mcp-target", self.ws.mcp_target.clone())))
                    .child(probed(
                        "ws-mcp-save",
                        Button::new("ws-mcp-save", "Add").size(ButtonSize::Sm).on_click(cx.listener(|this, _, _, cx| this.ws_add_mcp(cx))),
                    )),
            )
            .children(self.ws.error.clone().map(|error| div().text_xs().text_color(theme.destructive).child(error)))
            .children(self.ws.notice.clone().map(|notice| div().text_xs().text_color(theme.muted_foreground).child(notice)));
        Some(ConnectorParts { added: added.collect(), listed: devin_row.into_iter().chain(listed).collect(), custom })
    }

    /// Settings › Skills library: the skills.sh library and which workers have each.
    pub(in crate::shell) fn library_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono: SharedString = crate::tokens::fonts::mono(cx);
        let library = skills::home().map(|home| skills::level_skills(&skills::store(&home))).unwrap_or_default();
        let company = self.current_company();
        let rows = library.iter().map(|skill| {
            let users: Vec<String> = company
                .map(|c| c.profiles.iter().filter(|p| p.skills.iter().any(|(n, _)| *n == skill.name)).map(|p| p.name.clone()).collect())
                .unwrap_or_default();
            let users = div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if users.is_empty() { "no bot".to_string() } else { users.join(", ") })
                .into_any_element();
            let title = div().text_sm().child(skill.name.clone());
            match &skill.description {
                Some(description) => text_row(initials_tile(&skill.name, theme), title, description.clone(), users, theme),
                None => row(initials_tile(&skill.name, theme), title, crate::shell::display_path(&skill.path), users, &mono, theme),
            }
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(if library.is_empty() {
                div().text_sm().text_color(theme.muted_foreground).child("The library is empty. Skills installed with skills.sh show here.")
            } else {
                div().flex().flex_col().children(rows)
            })
            .child(
                div().child(Button::new("library-browse", "Browse skills.sh").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(
                    cx.listener(|_, _, _, cx| cx.open_url("https://skills.sh")),
                )),
            )
            .into_any_element()
    }

    /// Settings › You: who reports to you and what waits for you.
    pub(in crate::shell) fn you_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(company) = self.current_company() else { return div().into_any_element() };
        let reports: Vec<String> = company.profiles.iter().filter(|p| p.reports_to == GOD).map(|p| p.name.clone()).collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().flex().items_center().gap_4().child(crate::shell::molecules::foxes::you_avatar(56.0, theme)).child(
                div().flex().flex_col().gap_1().child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("You")).child(
                    div().text_sm().text_color(theme.muted_foreground).child(reports_line(&reports)),
                ),
            ))
            .child(div().text_sm().text_color(theme.muted_foreground).child(
                "Questions, approvals and hires from your bots come to Needs you. Your picture is avatar.png in Loomfox's folder.",
            ))
            .child(div().flex().gap_2().child(
                Button::new("you-shell", "Open a shell").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.close_settings(cx);
                        this.open_your_shell(window, cx);
                    },
                )),
            ))
            // Your own agent sessions browse as you: the same rules bots have, kept for you.
            .when(self.ws.worker == GOD, |this| {
                let mono: SharedString = crate::tokens::fonts::mono(cx);
                this.child(div().pt_4().child(self.ws_browser("Your session", "your session", &mono, theme, cx)))
            })
            .into_any_element()
    }

    /// The You page: points the shared editor at your browser rules (`GOD`).
    pub(in crate::shell) fn load_you_settings(&mut self) {
        let Some(company) = self.current_company().map(|company| company.path.clone()) else { return };
        self.ws.worker = GOD.to_string();
        self.ws.browser = browser::browser(&company, GOD).unwrap_or_default();
        self.ws.site_adding = false;
        self.ws.sign_adding = false;
        self.ws.site_open = None;
        self.ws.other_open = false;
        self.ws.error = None;
        self.ws.notice = None;
    }
}

/// Who reports to you, in a sentence that agrees in number: "Rae reports to you.", "Rae and Kit
/// report to you.", "Rae, Kit and Ivo report to you."
fn reports_line(names: &[String]) -> String {
    match names {
        [] => "No one reports to you yet.".into(),
        [one] => format!("{one} reports to you."),
        [rest @ .., last] => format!("{} and {last} report to you.", rest.join(", ")),
    }
}

/// See [`Shell::connector_parts`].
pub(in crate::shell) struct ConnectorParts {
    pub added: Vec<AnyElement>,
    pub listed: Vec<AnyElement>,
    pub custom: Div,
}

/// Where a connector's server is, in a line: its URL, or the command it runs (and the secrets
/// that command takes from your shell).
fn where_line(connector: &Connector) -> String {
    match connector.server() {
        Some(Server::Http { url, bearer_env: None, .. }) => url,
        Some(Server::Http { url, bearer_env: Some(name), .. }) => format!("needs {name} in your shell · {url}"),
        Some(Server::Stdio { command, args, secrets, .. }) => {
            let command = std::iter::once(command).chain(args).collect::<Vec<_>>().join(" ");
            // The part that matters first, so a narrow row keeps it.
            match secrets.as_slice() {
                [] if connector.local => format!("Runs on your Mac · {command}"),
                [] => command,
                secrets => format!("Runs on your Mac · needs {} in your shell · {command}", secrets.join(", ")),
            }
        },
        None => "not in the connectors list any more".into(),
    }
}

/// "Name" and "npx -y server" or "https://…" as a connector.
fn parse_target(name: &str, target: &str) -> Result<Connector, String> {
    if name.trim().is_empty() {
        return Err("Give the server a name.".into());
    }
    if target.starts_with("http://") || target.starts_with("https://") {
        return Ok(Connector { name: name.into(), url: target.into(), ..Connector::default() });
    }
    let mut words = target.split_whitespace().map(str::to_string);
    let command = words.next().ok_or("Enter the command that starts the server, or its URL.")?;
    Ok(Connector { name: name.into(), command, args: words.collect(), ..Connector::default() })
}

/// A page section: its heading (with a count) over its rows.
pub(in crate::shell) fn section(title: &str, count: Option<usize>, theme: &Theme) -> gpui::Div {
    div().flex().flex_col().gap_3().child(
        div()
            .flex()
            .items_baseline()
            .gap_2()
            .pb_1()
            .border_b_1()
            .border_color(theme.border)
            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
            .children(count.map(|n| div().text_xs().text_color(theme.muted_foreground).child(n.to_string()))),
    )
}

/// A form field: its label (and an action on its right, like "Suggest") on a 24px line, 6px
/// above the control. The Hire page and Worker settings build every field with it, so labels
/// and controls line up across a row's columns.
pub(in crate::shell) fn field(label: impl Into<SharedString>, action: Option<AnyElement>, control: impl IntoElement, theme: &Theme) -> gpui::Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .h(px(24.0))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().min_w_0().truncate().text_xs().text_color(theme.muted_foreground).child(label.into()))
                .children(action),
        )
        .child(control)
}

/// A row of fields in equal columns, 16px apart: the form's grid.
pub(in crate::shell) fn field_row(columns: u16) -> gpui::Div {
    div().grid().grid_cols(columns).gap_4()
}

/// A choice of agent: its mark on a 24px tile with the same 6px around it on every side, and
/// the tool's name as its maker writes it.
pub(in crate::shell) fn agent_choice(
    id: impl Into<gpui::ElementId>,
    agent: &str,
    label: &str,
    on: bool,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .h(px(36.0))
        .pl(px(5.0))
        .pr_3()
        .rounded(px(10.0))
        .border_1()
        .border_color(if on { brand::fox_orange() } else { theme.border })
        .when(on, |this| this.bg(gpui::rgb(0x1d1711)))
        .when(!on, |this| this.hover(|style| style.bg(brand::panel_raised())))
        .cursor_pointer()
        .child(crate::shell::atoms::logos::agent_mark(agent, label, 24.0))
        .child(div().text_sm().child(label.to_string()))
}

/// A pill to pick (a role, an example brief, an approval): 28px tall wherever it is.
pub(in crate::shell) fn pill_chip(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>, on: bool, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(28.0))
        .px_3()
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(if on { brand::fox_orange() } else { theme.border })
        .when(on, |this| this.bg(gpui::rgb(0x1d1711)))
        .when(!on, |this| this.hover(|style| style.bg(brand::panel_raised())))
        .text_xs()
        .cursor_pointer()
        .child(text.into())
}

/// A select's trigger, as wide as its column: the value, and a chevron at the right end.
pub(in crate::shell) fn select_trigger(id: &'static str, value: impl Into<SharedString>, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .h(px(32.0))
        .px_2p5()
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .cursor_pointer()
        .child(div().flex_1().min_w_0().truncate().text_sm().child(value.into()))
        .child(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.muted_foreground))
}

pub(in crate::shell) fn tag(text: &'static str, theme: &Theme) -> gpui::Div {
    div().px_2().rounded(px(6.0)).border_1().border_color(theme.border).text_xs().text_color(theme.muted_foreground).child(text)
}

pub(in crate::shell) fn initials_tile(name: &str, theme: &Theme) -> AnyElement {
    div()
        .flex_none()
        .size(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.0))
        .bg(brand::panel_raised())
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(loomfox_core::initials(&name.replace(['-', '_'], " ")))
        .into_any_element()
}

/// A settings row whose subline is prose (a description), in the body font.
pub(in crate::shell) fn text_row(tile: AnyElement, title: impl IntoElement, line: String, control: AnyElement, theme: &Theme) -> AnyElement {
    row_in(tile, title, line, control, None, theme)
}

/// A settings row: tile, title, a mono subline (a command or path), and a control on the right.
pub(in crate::shell) fn row(tile: AnyElement, title: impl IntoElement, line: String, control: AnyElement, mono: &SharedString, theme: &Theme) -> AnyElement {
    row_in(tile, title, line, control, Some(mono.clone()), theme)
}

fn row_in(tile: AnyElement, title: impl IntoElement, line: String, control: AnyElement, font: Option<SharedString>, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .py_2()
        .border_b_1()
        .border_color(theme.border.opacity(0.5))
        .child(tile)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(title)
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .when_some(font, |this, font| this.font_family(font))
                        .text_color(theme.muted_foreground)
                        .child(line),
                ),
        )
        .child(control)
        .into_any_element()
}

/// "Unsaved changes. · Discard · Save" under an editor; `{prefix}-discard` and `{prefix}-save`.
fn edit_bar(
    prefix: &str,
    note: String,
    theme: &Theme,
    discard: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    save: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let (discard_id, save_id) = (format!("{prefix}-discard"), format!("{prefix}-save"));
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().text_xs().text_color(theme.muted_foreground).child(note))
        .child(probed(
            discard_id.clone(),
            Button::new(SharedString::from(discard_id), "Discard").variant(ButtonVariant::Ghost).size(ButtonSize::Sm).on_click(discard),
        ))
        .child(probed(save_id.clone(), Button::new(SharedString::from(save_id), "Save").size(ButtonSize::Sm).on_click(save)))
}

fn policy_label(policy: Policy) -> &'static str {
    match policy {
        Policy::Own => "On its own",
        Policy::Ask => "Ask me",
        Policy::Never => "Never",
    }
}

fn site_label(policy: Policy) -> &'static str {
    match policy {
        Policy::Own => "Allowed",
        Policy::Ask => "Ask first",
        Policy::Never => "Blocked",
    }
}

#[cfg(test)]
mod tests {
    use super::reports_line;

    #[test]
    fn who_reports_to_you_agrees_in_number() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(reports_line(&[]), "No one reports to you yet.");
        assert_eq!(reports_line(&names(&["Rae"])), "Rae reports to you.");
        assert_eq!(reports_line(&names(&["Rae", "Kit"])), "Rae and Kit report to you.");
        assert_eq!(reports_line(&names(&["Rae", "Kit", "Ivo"])), "Rae, Kit and Ivo report to you.");
    }
}
